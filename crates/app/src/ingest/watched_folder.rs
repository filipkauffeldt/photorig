use std::path::PathBuf;

use photorig_core::CardId;
use photorig_core::path::display_path;
use photorig_ingest::{Card, FileBatch, FolderWatcher};

use super::media::Media;
use super::order::IngestOrder;
use super::runs::{CardRun, FailedFile, MOST_FAILURES_LISTED, failure_paragraphs, paragraphs_of};
use crate::library::file_name;
use crate::view_text::grouped_thousands;

pub(crate) struct WatchedFolder {
    pub(crate) card: Card,
    pub(crate) order: IngestOrder,
    // Tells a stopped watcher's late messages from those of the one that replaced it.
    pub(crate) serial: u64,
    pub(crate) watcher: FolderWatcher,
    pub(crate) progress: WatchProgress,
}

impl WatchedFolder {
    pub(crate) fn end_batch(&mut self) -> Option<FileBatch> {
        let waiting = self.progress.end_batch();
        // No later batch holds the files of a rejected one.
        if self.progress.forget_rejection() {
            self.watcher.offer_everything_again();
        }
        waiting
    }
}

#[derive(Debug, Default)]
pub(crate) struct WatchProgress {
    pub(crate) run: Option<CardRun>,
    next_batch: Option<FileBatch>,
    ingested: u32,
    failures: Vec<FailedFile>,
    rejection: Option<FailedFile>,
    pub(crate) incomplete: Vec<PathBuf>,
    pub(crate) is_waiting: bool,
    missing: Option<PathBuf>,
}

impl WatchProgress {
    pub(crate) fn batch_to_start(
        &mut self,
        card: CardId,
        name: &str,
        batch: FileBatch,
    ) -> Option<FileBatch> {
        if self.run.is_some() {
            match &mut self.next_batch {
                Some(waiting) => waiting.absorb(batch),
                None => self.next_batch = Some(batch),
            }
            return None;
        }
        self.forget_failures_tried_again(&batch);
        self.run = Some(CardRun::starting(card, name, Media::Folder));
        Some(batch)
    }

    pub(crate) fn end_batch(&mut self) -> Option<FileBatch> {
        let run = self.run.take()?;
        self.ingested += run.copied();
        self.failures.extend(run.into_failures());
        self.next_batch.take()
    }

    // why: whatever has not been copied is offered again once the wait is over.
    pub(crate) fn wait_for_everything_again(&mut self, missing: Option<PathBuf>) {
        self.is_waiting = true;
        self.missing = missing;
        self.next_batch = None;
    }

    pub(crate) fn stop_waiting(&mut self) {
        self.is_waiting = false;
        self.missing = None;
    }

    pub(crate) fn abandon_batches(&mut self) {
        self.next_batch = None;
        self.rejection = None;
        self.ingested += self.run.take().map_or(0, |run| run.copied());
    }

    pub(crate) fn reject_batch(&mut self, rejection: FailedFile) -> Option<FileBatch> {
        self.rejection = Some(rejection);
        self.end_batch()
    }

    pub(crate) fn forget_rejection(&mut self) -> bool {
        self.rejection.take().is_some()
    }

    pub(crate) fn ingested_text(&self) -> String {
        let ingested = self.ingested + self.run.as_ref().map_or(0, CardRun::copied);
        let ingested = format!("{} ingested", grouped_thousands(ingested as usize));
        match self.is_waiting {
            true => format!("Waiting, {ingested}"),
            false => ingested,
        }
    }

    pub(crate) fn problem_text(&self) -> Option<String> {
        let (without_metadata, failed): (Vec<_>, Vec<_>) = self
            .all_failures()
            .partition(|failure| failure.copied_anyway);
        let counts = [
            (failed.len(), "failed"),
            (without_metadata.len(), "without metadata"),
            (self.incomplete.len(), "incomplete"),
        ];
        let counted = counts
            .into_iter()
            .filter(|(number, _)| *number > 0)
            .map(|(number, what)| format!("{} {what}", grouped_thousands(number)));
        let missing = (self.missing.iter()).map(|path| format!("{} missing", file_name(path)));
        let problems: Vec<String> = missing.chain(counted).collect();
        (!problems.is_empty()).then(|| problems.join(", "))
    }

    pub(crate) fn problem_details(&self) -> Option<String> {
        let missing = (self.missing.iter()).map(|path| format!("Missing\n{}", display_path(path)));
        let mut paragraphs: Vec<String> = missing.collect();
        paragraphs.extend(failure_paragraphs(self.all_failures()));
        paragraphs.extend(self.incomplete_paragraph());
        paragraphs_of(paragraphs)
    }

    fn all_failures(&self) -> impl Iterator<Item = &FailedFile> {
        let running = self.run.iter().flat_map(CardRun::failures);
        self.failures.iter().chain(&self.rejection).chain(running)
    }

    fn forget_failures_tried_again(&mut self, batch: &FileBatch) {
        let tried_again: Vec<String> = batch.file_names().collect();
        self.failures
            .retain(|failure| !tried_again.contains(&failure.name));
    }

    fn incomplete_paragraph(&self) -> Option<String> {
        if self.incomplete.is_empty() {
            return None;
        }
        let mut lines = vec!["Incomplete".to_owned()];
        lines.extend(
            self.incomplete
                .iter()
                .take(MOST_FAILURES_LISTED)
                .map(|file| file.display().to_string()),
        );
        let unlisted = self.incomplete.len().saturating_sub(MOST_FAILURES_LISTED);
        if unlisted > 0 {
            lines.push(format!("and {} more", grouped_thousands(unlisted)));
        }
        Some(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use photorig_ingest::{FolderEvent, FolderPoll, WatchPace};

    use super::*;

    fn batch_holding(folder: &Path, name: &str) -> FileBatch {
        let empty_scan_jpeg = [0xFF, 0xD8, 0xFF, 0xDA, 0, 2, 0xFF, 0xD9];
        std::fs::write(folder.join(name), empty_scan_jpeg).unwrap();
        let pace = WatchPace {
            steady_for: Duration::ZERO,
            ..WatchPace::default()
        };
        let mut poll = FolderPoll::new(&Card::open(folder).unwrap(), pace);
        let events = poll.poll(Instant::now());
        let ready = events.into_iter().find_map(|event| match event {
            FolderEvent::Ready(batch) => Some(batch),
            _ => None,
        });
        ready.expect("a steady file is ready")
    }

    #[test]
    fn a_batch_waits_for_the_one_copying_and_a_file_tried_again_forgets_its_failure() {
        let folder = tempfile::tempdir().unwrap();
        let mut progress = WatchProgress::default();
        let start = |progress: &mut WatchProgress, batch| {
            progress.batch_to_start(CardId(1), "Incoming", batch)
        };
        assert!(start(&mut progress, batch_holding(folder.path(), "a1.jpg")).is_some());
        progress.run.as_mut().unwrap().record_failure(FailedFile {
            name: "a1.jpg".into(),
            reason: "disk full".into(),
            copied_anyway: false,
        });

        assert!(start(&mut progress, batch_holding(folder.path(), "a1.jpg")).is_none());
        let waiting = progress.end_batch().expect("the batch that waited");
        assert_eq!(progress.problem_text().as_deref(), Some("1 failed"));

        start(&mut progress, waiting);
        assert_eq!(progress.problem_text(), None);
    }
}
