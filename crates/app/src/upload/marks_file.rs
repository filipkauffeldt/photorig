use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use chrono::{DateTime, Utc};
use photorig_core::file_replacement::replace_file;
use photorig_core::path::display_path;

use crate::contained_panic::contain_a_panic;

pub(crate) const KEPT_UPLOAD_MARKS: usize = 100_000;

const HEADER: &str = "cull upload marks 2";
const FIRST_VERSION_HEADER: &str = "cull upload marks 1";
const SENT: &str = "sent";
const FAILED: &str = "failed";
const CLEARED: &str = "cleared";
const BAD_EXTENSION: &str = "bad";
const STALE_LINES_ALLOWED: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeptMark {
    Sent,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SendAttempt {
    pub(crate) outcome: KeptMark,
    pub(crate) details: Option<SendDetails>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SendDetails {
    pub(crate) finished_at: DateTime<Utc>,
    pub(crate) destination: Arc<str>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MarkChange {
    pub(crate) photo: PathBuf,
    pub(crate) attempt: Option<SendAttempt>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ReplayedMarks {
    pub(crate) oldest_first: Vec<(PathBuf, SendAttempt)>,
    pub(crate) needs_rewriting: bool,
}

#[derive(Debug, Default)]
pub(crate) struct DestinationNames {
    shared: HashSet<Arc<str>>,
}

impl DestinationNames {
    pub(crate) fn share(&mut self, name: &str) -> Arc<str> {
        if let Some(known) = self.shared.get(name) {
            return known.clone();
        }
        let added: Arc<str> = Arc::from(name);
        self.shared.insert(added.clone());
        added
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileVersion {
    One,
    Two,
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
    let version = version_named_by(lines.next()?)?;
    let mut destinations = DestinationNames::default();
    let mut histories: HashMap<PathBuf, Vec<(usize, SendAttempt)>> = HashMap::new();
    let mut lines_read = 0;
    let changes = lines.filter_map(|line| change_on_line(line, version, &mut destinations));
    for (position, change) in changes.enumerate() {
        lines_read += 1;
        apply_change(&mut histories, change, position, version);
    }
    let oldest_first = most_recent_sends_oldest_first(histories);
    let needs_rewriting =
        version == FileVersion::One || lines_read > oldest_first.len() + STALE_LINES_ALLOWED;
    Some(ReplayedMarks {
        oldest_first,
        needs_rewriting,
    })
}

fn version_named_by(header: &str) -> Option<FileVersion> {
    match header {
        HEADER => Some(FileVersion::Two),
        FIRST_VERSION_HEADER => Some(FileVersion::One),
        _ => None,
    }
}

fn apply_change(
    histories: &mut HashMap<PathBuf, Vec<(usize, SendAttempt)>>,
    change: MarkChange,
    position: usize,
    version: FileVersion,
) {
    let Some(attempt) = change.attempt else {
        histories.remove(&change.photo);
        return;
    };
    let history = histories.entry(change.photo).or_default();
    if version == FileVersion::One {
        history.clear();
    }
    history.push((position, attempt));
}

fn most_recent_sends_oldest_first(
    histories: HashMap<PathBuf, Vec<(usize, SendAttempt)>>,
) -> Vec<(PathBuf, SendAttempt)> {
    let mut sends: Vec<(usize, PathBuf, SendAttempt)> = histories
        .into_iter()
        .flat_map(|(photo, history)| {
            history
                .into_iter()
                .map(move |(position, attempt)| (position, photo.clone(), attempt))
        })
        .collect();
    sends.sort_unstable_by_key(|(position, _, _)| *position);
    let beyond_the_bound = sends.len().saturating_sub(KEPT_UPLOAD_MARKS);
    sends.drain(..beyond_the_bound);
    sends
        .into_iter()
        .map(|(_, photo, attempt)| (photo, attempt))
        .collect()
}

pub(crate) fn line_of(change: &MarkChange) -> Option<String> {
    let photo = change.photo.to_str().filter(|text| !text.contains('\n'))?;
    let head = match &change.attempt {
        Some(attempt) => head_of(attempt),
        None => CLEARED.to_owned(),
    };
    Some(format!("{head}\t{photo}\n"))
}

fn head_of(attempt: &SendAttempt) -> String {
    let keyword = match attempt.outcome {
        KeptMark::Sent => SENT,
        KeptMark::Failed => FAILED,
    };
    match &attempt.details {
        Some(details) => format!(
            "{keyword} {} {}",
            details.finished_at.timestamp(),
            on_one_line_without_tabs(&details.destination)
        ),
        None => keyword.to_owned(),
    }
}

fn on_one_line_without_tabs(name: &str) -> String {
    name.replace(['\t', '\n', '\r'], " ")
}

fn change_on_line(
    line: &str,
    version: FileVersion,
    destinations: &mut DestinationNames,
) -> Option<MarkChange> {
    match version {
        FileVersion::One => change_on_first_version_line(line),
        FileVersion::Two => change_on_second_version_line(line, destinations),
    }
}

fn change_on_first_version_line(line: &str) -> Option<MarkChange> {
    let (keyword, photo) = line.split_once(' ')?;
    let outcome = match keyword {
        SENT => Some(KeptMark::Sent),
        FAILED => Some(KeptMark::Failed),
        CLEARED => None,
        _ => return None,
    };
    (!photo.is_empty()).then(|| MarkChange {
        photo: PathBuf::from(photo),
        attempt: outcome.map(|outcome| SendAttempt {
            outcome,
            details: None,
        }),
    })
}

fn change_on_second_version_line(
    line: &str,
    destinations: &mut DestinationNames,
) -> Option<MarkChange> {
    let (head, photo) = line.split_once('\t')?;
    if photo.is_empty() {
        return None;
    }
    let (keyword, details) = match head.split_once(' ') {
        Some((keyword, details)) => (keyword, Some(details)),
        None => (head, None),
    };
    let outcome = match keyword {
        SENT => KeptMark::Sent,
        FAILED => KeptMark::Failed,
        CLEARED => {
            return Some(MarkChange {
                photo: PathBuf::from(photo),
                attempt: None,
            });
        }
        _ => return None,
    };
    let details = match details {
        Some(details) => Some(details_in(details, destinations)?),
        None => None,
    };
    Some(MarkChange {
        photo: PathBuf::from(photo),
        attempt: Some(SendAttempt { outcome, details }),
    })
}

fn details_in(text: &str, destinations: &mut DestinationNames) -> Option<SendDetails> {
    let (seconds, destination) = text.split_once(' ')?;
    let finished_at = DateTime::from_timestamp(seconds.parse().ok()?, 0)?;
    Some(SendDetails {
        finished_at,
        destination: destinations.share(destination),
    })
}

enum JournalWork {
    Append(MarkChange),
    Rewrite(Vec<(PathBuf, SendAttempt)>),
}

pub(crate) struct MarksJournal {
    work: Option<Sender<JournalWork>>,
    writer: Option<JoinHandle<()>>,
}

impl MarksJournal {
    pub(crate) fn start(path: PathBuf) -> Result<Self, MarksFileError> {
        Self::start_writing_with(path, write_batch)
    }

    fn start_writing_with(
        path: PathBuf,
        write: impl Fn(&Path, Vec<JournalWork>) -> std::io::Result<()> + Send + 'static,
    ) -> Result<Self, MarksFileError> {
        let (work, received) = mpsc::channel();
        let writer = std::thread::Builder::new()
            .name("upload-marks".into())
            .spawn(move || write_what_arrives(&path, received, write))
            .map_err(|source| MarksFileError::NoWriter { source })?;
        Ok(Self {
            work: Some(work),
            writer: Some(writer),
        })
    }

    pub(crate) fn record(&self, change: MarkChange) {
        self.send(JournalWork::Append(change));
    }

    pub(crate) fn rewrite(&self, oldest_first: Vec<(PathBuf, SendAttempt)>) {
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

fn write_what_arrives(
    path: &Path,
    received: Receiver<JournalWork>,
    write: impl Fn(&Path, Vec<JournalWork>) -> std::io::Result<()>,
) {
    while let Ok(first) = received.recv() {
        let waiting = std::iter::once(first).chain(received.try_iter()).collect();
        match contain_a_panic(|| write(path, waiting)) {
            Ok(Ok(())) => {}
            Ok(Err(failure)) => eprintln!("upload marks: {failure}"),
            Err(stopped) => eprintln!("upload marks: {stopped}"),
        }
    }
}

fn write_batch(path: &Path, batch: Vec<JournalWork>) -> std::io::Result<()> {
    let mut lines_to_append = String::new();
    for work in batch {
        match work {
            JournalWork::Append(change) => lines_to_append.extend(line_of(&change)),
            JournalWork::Rewrite(oldest_first) => {
                lines_to_append.clear();
                rewrite_the_whole_file(path, oldest_first)?;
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
        .read(true)
        .append(true)
        .open(path)?;
    if file.metadata()?.len() == 0 {
        writeln!(file, "{HEADER}")?;
    } else if ends_mid_line(&mut file)? {
        writeln!(file)?;
    }
    file.write_all(lines.as_bytes())
}

fn ends_mid_line(file: &mut std::fs::File) -> std::io::Result<bool> {
    let length = file.metadata()?.len();
    if length == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last_byte = [0u8; 1];
    file.read_exact(&mut last_byte)?;
    Ok(last_byte[0] != b'\n')
}

fn rewrite_the_whole_file(
    path: &Path,
    oldest_first: Vec<(PathBuf, SendAttempt)>,
) -> std::io::Result<()> {
    let mut text = format!("{HEADER}\n");
    for (photo, attempt) in oldest_first {
        text.extend(line_of(&MarkChange {
            photo,
            attempt: Some(attempt),
        }));
    }
    replace_file(path, text.as_bytes())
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

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap()
    }

    fn attempt(outcome: KeptMark, seconds: i64, destination: &str) -> SendAttempt {
        SendAttempt {
            outcome,
            details: Some(SendDetails {
                finished_at: at(seconds),
                destination: Arc::from(destination),
            }),
        }
    }

    fn change(photo: &str, attempt: SendAttempt) -> MarkChange {
        MarkChange {
            photo: PathBuf::from(photo),
            attempt: Some(attempt),
        }
    }

    fn sent(photo: &str) -> MarkChange {
        change(photo, attempt(KeptMark::Sent, 1_765_117_920, "TT Bild FTP"))
    }

    fn cleared(photo: &str) -> MarkChange {
        MarkChange {
            photo: PathBuf::from(photo),
            attempt: None,
        }
    }

    fn journal_of(changes: &[MarkChange]) -> String {
        let lines: String = changes.iter().filter_map(line_of).collect();
        format!("{HEADER}\n{lines}")
    }

    fn marks_in(text: &str) -> Vec<(PathBuf, SendAttempt)> {
        replay(text).unwrap().oldest_first
    }

    fn photos_in(text: &str) -> Vec<PathBuf> {
        marks_in(text).into_iter().map(|(photo, _)| photo).collect()
    }

    fn without_details(outcome: KeptMark) -> SendAttempt {
        SendAttempt {
            outcome,
            details: None,
        }
    }

    #[test]
    fn times_destinations_and_every_send_of_a_photo_survive_the_trip() {
        let sends = [
            change(
                "/a/1.NEF",
                attempt(KeptMark::Sent, 1_765_116_300, "Club Dropbox"),
            ),
            change(
                "/a/2.NEF",
                attempt(KeptMark::Failed, 1_765_116_400, "TT Bild FTP"),
            ),
            change(
                "/a/1.NEF",
                attempt(KeptMark::Sent, 1_765_117_920, "TT Bild FTP"),
            ),
        ];

        let replayed = marks_in(&journal_of(&sends));

        let expected: Vec<(PathBuf, SendAttempt)> = sends
            .into_iter()
            .map(|sent| (sent.photo, sent.attempt.unwrap()))
            .collect();
        assert_eq!(replayed, expected);
    }

    #[test]
    fn a_cleared_mark_forgets_every_send_of_its_photo() {
        let text = journal_of(&[
            sent("/a/1.NEF"),
            sent("/a/2.NEF"),
            sent("/a/1.NEF"),
            cleared("/a/1.NEF"),
            sent("/a/3.NEF"),
        ]);

        assert_eq!(
            photos_in(&text),
            [PathBuf::from("/a/2.NEF"), PathBuf::from("/a/3.NEF")]
        );
    }

    #[test]
    fn a_version_one_file_still_loads_with_the_latest_mark_of_each_photo_and_no_details() {
        let text = "cull upload marks 1\n\
            sent /a/1.NEF\n\
            failed /a/2.NEF\n\
            sent /a/3.NEF\n\
            cleared /a/1.NEF\n\
            sent /a/2.NEF\n\
            failed /Match day/_DSC0001.NEF\n";

        let replayed = replay(text).unwrap();

        assert_eq!(
            replayed.oldest_first,
            [
                (PathBuf::from("/a/3.NEF"), without_details(KeptMark::Sent)),
                (PathBuf::from("/a/2.NEF"), without_details(KeptMark::Sent)),
                (
                    PathBuf::from("/Match day/_DSC0001.NEF"),
                    without_details(KeptMark::Failed)
                ),
            ]
        );
        assert!(replayed.needs_rewriting);
    }

    #[test]
    fn only_the_most_recent_hundred_thousand_sends_are_kept() {
        let changes: Vec<MarkChange> = (0..KEPT_UPLOAD_MARKS + 3)
            .map(|number| sent(&format!("/a/{}.NEF", number % (KEPT_UPLOAD_MARKS / 2))))
            .collect();

        let replayed = replay(&journal_of(&changes)).unwrap();

        assert_eq!(replayed.oldest_first.len(), KEPT_UPLOAD_MARKS);
        assert_eq!(replayed.oldest_first[0].0, PathBuf::from("/a/3.NEF"));
    }

    #[test]
    fn a_journal_mostly_made_of_stale_lines_asks_to_be_compacted() {
        let flipping: Vec<MarkChange> = (0..STALE_LINES_ALLOWED + 2)
            .flat_map(|_| [sent("/a/1.NEF"), cleared("/a/1.NEF")])
            .collect();

        assert!(replay(&journal_of(&flipping)).unwrap().needs_rewriting);
        assert!(
            !replay(&journal_of(&flipping[..10]))
                .unwrap()
                .needs_rewriting
        );
    }

    #[test]
    fn paths_and_destinations_with_spaces_and_tabs_survive_and_unknown_lines_are_skipped() {
        let text = format!(
            "{}renamed\t/a/x.NEF\nsent\nsent \t/a/y.NEF\nsent soon Agency\t/a/z.NEF\n",
            journal_of(&[change(
                r"C:\Match day\_DSC0001	2.NEF",
                attempt(KeptMark::Sent, 1_765_117_920, "TT\tBild FTP")
            )])
        );

        assert_eq!(
            marks_in(&text),
            [(
                PathBuf::from(r"C:\Match day\_DSC0001	2.NEF"),
                attempt(KeptMark::Sent, 1_765_117_920, "TT Bild FTP")
            )]
        );
    }

    #[test]
    fn a_file_without_a_known_header_is_not_a_marks_file() {
        assert_eq!(replay("sent\t/a/1.NEF\n"), None);
        assert_eq!(replay("cull upload marks 3\nsent\t/a/1.NEF\n"), None);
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
            journal.rewrite(vec![(
                PathBuf::from("/a/9.NEF"),
                without_details(KeptMark::Failed),
            )]);
            journal.record(sent("/a/3.NEF"));
        }

        assert_eq!(
            load(&path).unwrap().unwrap().oldest_first,
            [
                (PathBuf::from("/a/9.NEF"), without_details(KeptMark::Failed)),
                (
                    PathBuf::from("/a/3.NEF"),
                    attempt(KeptMark::Sent, 1_765_117_920, "TT Bild FTP")
                ),
            ]
        );
    }

    #[test]
    fn a_write_that_panics_does_not_stop_the_next_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-marks.txt");
        let (tried, writes) = mpsc::channel();
        let journal = MarksJournal::start_writing_with(path.clone(), move |path, batch| {
            tried.send(()).unwrap();
            let is_rewrite = matches!(batch.first(), Some(JournalWork::Rewrite(_)));
            assert!(!is_rewrite, "writing fails");
            write_batch(path, batch)
        })
        .unwrap();
        journal.rewrite(Vec::new());
        writes.recv().unwrap();

        journal.record(sent("/a/1.NEF"));
        drop(journal);

        assert_eq!(load(&path).unwrap().unwrap().oldest_first.len(), 1);
    }

    #[test]
    fn a_line_cut_short_by_a_crash_does_not_swallow_the_next_mark() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-marks.txt");
        let complete = sent("/photos/DSC_0001.NEF");
        let fragment = "sent 1765117999 TT Bi";
        let text = format!("{}{fragment}", journal_of(&[complete]));
        std::fs::write(&path, text).unwrap();
        let new_mark = change(
            "/photos/DSC_0002.NEF",
            attempt(KeptMark::Sent, 1_765_118_000, "Agency Dropbox"),
        );

        {
            let journal = MarksJournal::start(path.clone()).unwrap();
            journal.record(new_mark.clone());
        }

        assert_eq!(
            load(&path).unwrap().unwrap().oldest_first,
            [
                (
                    PathBuf::from("/photos/DSC_0001.NEF"),
                    attempt(KeptMark::Sent, 1_765_117_920, "TT Bild FTP")
                ),
                (new_mark.photo, new_mark.attempt.unwrap()),
            ]
        );
    }

    #[test]
    fn compaction_keeps_the_times_destinations_and_every_send() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-marks.txt");
        let kept = [
            change(
                "/a/1.NEF",
                attempt(KeptMark::Sent, 1_765_116_300, "Club Dropbox"),
            ),
            change(
                "/a/1.NEF",
                attempt(KeptMark::Sent, 1_765_117_920, "TT Bild FTP"),
            ),
            change(
                "/a/2.NEF",
                attempt(KeptMark::Failed, 1_765_117_980, "TT Bild FTP"),
            ),
        ];
        let stale =
            (0..STALE_LINES_ALLOWED + 2).flat_map(|_| [sent("/a/3.NEF"), cleared("/a/3.NEF")]);
        let mut text = journal_of(&stale.collect::<Vec<_>>());
        text.push_str(&kept.iter().filter_map(line_of).collect::<String>());
        std::fs::write(&path, text).unwrap();
        let before = load(&path).unwrap().unwrap();
        assert!(before.needs_rewriting);

        MarksJournal::start(path.clone())
            .unwrap()
            .rewrite(before.oldest_first.clone());

        let after = load(&path).unwrap().unwrap();
        assert_eq!(after.oldest_first, before.oldest_first);
        assert_eq!(after.oldest_first.len(), 3);
        assert!(!after.needs_rewriting);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap().lines().count(),
            1 + kept.len()
        );
    }

    #[test]
    fn a_version_one_file_is_rewritten_as_version_two() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-marks.txt");
        std::fs::write(&path, "cull upload marks 1\nsent /a/1.NEF\n").unwrap();
        let before = load(&path).unwrap().unwrap();

        {
            let journal = MarksJournal::start(path.clone()).unwrap();
            journal.rewrite(before.oldest_first.clone());
            journal.record(sent("/a/1.NEF"));
        }

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("cull upload marks 2\n"), "{text}");
        assert_eq!(
            load(&path).unwrap().unwrap().oldest_first,
            [
                (PathBuf::from("/a/1.NEF"), without_details(KeptMark::Sent)),
                (
                    PathBuf::from("/a/1.NEF"),
                    attempt(KeptMark::Sent, 1_765_117_920, "TT Bild FTP")
                ),
            ]
        );
    }
}
