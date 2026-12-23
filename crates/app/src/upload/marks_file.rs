use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use photorig_core::path::display_path;

pub(crate) const KEPT_UPLOAD_MARKS: usize = 100_000;

const HEADER: &str = "cull upload marks 2";
const FIRST_VERSION_HEADER: &str = "cull upload marks 1";
const SENT: &str = "sent";
const FAILED: &str = "failed";
const CLEARED: &str = "cleared";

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
struct MarkLine {
    photo: PathBuf,
    attempt: Option<SendAttempt>,
}

#[derive(Debug, Clone)]
pub(crate) enum MarkWrite {
    Add {
        photo: PathBuf,
        attempt: SendAttempt,
    },
    Forget {
        photo: PathBuf,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
    },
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
}

pub(crate) fn load(path: &Path) -> Result<Option<Vec<(PathBuf, SendAttempt)>>, MarksFileError> {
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

fn replay(text: &str) -> Option<Vec<(PathBuf, SendAttempt)>> {
    let mut lines = text.lines();
    let version = version_named_by(lines.next()?)?;
    let mut destinations = DestinationNames::default();
    let mut histories: HashMap<PathBuf, Vec<(usize, SendAttempt)>> = HashMap::new();
    let changes = lines.filter_map(|line| change_on_line(line, version, &mut destinations));
    for (position, change) in changes.enumerate() {
        apply_change(&mut histories, change, position, version);
    }
    Some(most_recent_sends_oldest_first(histories))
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
    change: MarkLine,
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

fn change_on_line(
    line: &str,
    version: FileVersion,
    destinations: &mut DestinationNames,
) -> Option<MarkLine> {
    match version {
        FileVersion::One => change_on_first_version_line(line),
        FileVersion::Two => change_on_second_version_line(line, destinations),
    }
}

fn change_on_first_version_line(line: &str) -> Option<MarkLine> {
    let (keyword, photo) = line.split_once(' ')?;
    let outcome = match keyword {
        SENT => Some(KeptMark::Sent),
        FAILED => Some(KeptMark::Failed),
        CLEARED => None,
        _ => return None,
    };
    (!photo.is_empty()).then(|| MarkLine {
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
) -> Option<MarkLine> {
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
            return Some(MarkLine {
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
    Some(MarkLine {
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

#[cfg(test)]
mod tests {
    use super::*;

    const SENT_1: &str = "sent 1765117920 TT Bild FTP\t/a/1.NEF\n";

    fn attempt(outcome: KeptMark, seconds: i64, destination: &str) -> SendAttempt {
        SendAttempt {
            outcome,
            details: Some(SendDetails {
                finished_at: DateTime::from_timestamp(seconds, 0).unwrap(),
                destination: Arc::from(destination),
            }),
        }
    }

    fn sent(photo: &str) -> String {
        format!("sent 1765117920 TT Bild FTP\t{photo}\n")
    }

    fn journal_of(lines: &[&str]) -> String {
        format!("{HEADER}\n{}", lines.concat())
    }

    fn photos_in(text: &str) -> Vec<PathBuf> {
        let marks = replay(text).unwrap();
        marks.into_iter().map(|(photo, _)| photo).collect()
    }

    fn without_details(outcome: KeptMark) -> SendAttempt {
        SendAttempt {
            outcome,
            details: None,
        }
    }

    #[test]
    fn times_destinations_and_every_send_of_a_photo_survive_the_trip() {
        let text = journal_of(&[
            "sent 1765116300 Club Dropbox\t/a/1.NEF\n",
            "failed 1765116400 TT Bild FTP\t/a/2.NEF\n",
            SENT_1,
        ]);

        assert_eq!(
            replay(&text).unwrap(),
            [
                (
                    PathBuf::from("/a/1.NEF"),
                    attempt(KeptMark::Sent, 1_765_116_300, "Club Dropbox")
                ),
                (
                    PathBuf::from("/a/2.NEF"),
                    attempt(KeptMark::Failed, 1_765_116_400, "TT Bild FTP")
                ),
                (
                    PathBuf::from("/a/1.NEF"),
                    attempt(KeptMark::Sent, 1_765_117_920, "TT Bild FTP")
                ),
            ]
        );
    }

    #[test]
    fn a_cleared_mark_forgets_every_send_of_its_photo() {
        let text = journal_of(&[
            SENT_1,
            &sent("/a/2.NEF"),
            SENT_1,
            "cleared\t/a/1.NEF\n",
            &sent("/a/3.NEF"),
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

        assert_eq!(
            replay(text).unwrap(),
            [
                (PathBuf::from("/a/3.NEF"), without_details(KeptMark::Sent)),
                (PathBuf::from("/a/2.NEF"), without_details(KeptMark::Sent)),
                (
                    PathBuf::from("/Match day/_DSC0001.NEF"),
                    without_details(KeptMark::Failed)
                ),
            ]
        );
    }

    #[test]
    fn only_the_most_recent_hundred_thousand_sends_are_kept() {
        let lines: String = (0..KEPT_UPLOAD_MARKS + 3)
            .map(|number| sent(&format!("/a/{}.NEF", number % (KEPT_UPLOAD_MARKS / 2))))
            .collect();

        let photos = photos_in(&journal_of(&[&lines]));

        assert_eq!(photos.len(), KEPT_UPLOAD_MARKS);
        assert_eq!(photos[0], PathBuf::from("/a/3.NEF"));
    }

    #[test]
    fn paths_and_destinations_with_spaces_and_tabs_survive_and_unknown_lines_are_skipped() {
        let text = journal_of(&[
            "sent 1765117920 TT Bild FTP\tC:\\Match day\\_DSC0001\t2.NEF\n",
            "renamed\t/a/x.NEF\nsent\nsent \t/a/y.NEF\nsent soon Agency\t/a/z.NEF\n",
            "sent 1765117999 TT Bi",
        ]);

        assert_eq!(
            replay(&text).unwrap(),
            [(
                PathBuf::from("C:\\Match day\\_DSC0001\t2.NEF"),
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
}
