use std::time::{Duration, Instant};

use photorig_core::{CardId, FileCounts, FileTiming};

use super::media::Media;
use crate::problem::Problem;
use crate::view_text::grouped_thousands;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CardStatus {
    Copying,
    Done,
    Cancelled,
    Removed,
    Rejected(Problem),
    Failed(Problem),
}

pub(super) const MOST_FAILURES_LISTED: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FailedFile {
    pub(crate) name: String,
    pub(crate) reason: String,
    pub(crate) copied_anyway: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct CardRun {
    pub(crate) card: CardId,
    pub(crate) name: String,
    pub(crate) media: Media,
    pub(crate) status: CardStatus,
    pub(crate) cancel_requested: bool,
    files_done: u32,
    files_total: u32,
    counts: FileCounts,
    failures: Vec<FailedFile>,
    bytes_done: u64,
    bytes_total: u64,
    timing: FileTiming,
    write_and_sync: Duration,
    pub(crate) started: Instant,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CardProgress {
    pub(crate) card: CardId,
    pub(crate) name: String,
    pub(crate) speed: String,
    pub(crate) read_speed: String,
    pub(crate) write_speed: String,
    pub(crate) done: u32,
    pub(crate) total: u32,
    pub(crate) media: String,
    pub(crate) time_left: String,
    pub(crate) problem: String,
    pub(crate) rejection: Option<Problem>,
    pub(crate) lists_failures: bool,
    pub(crate) can_cancel: bool,
}

impl CardRun {
    pub(crate) fn starting(card: CardId, name: &str, media: Media) -> Self {
        Self {
            card,
            name: name.to_owned(),
            media,
            status: CardStatus::Copying,
            cancel_requested: false,
            files_done: 0,
            files_total: 0,
            counts: FileCounts::default(),
            failures: Vec::new(),
            bytes_done: 0,
            bytes_total: 0,
            timing: FileTiming::default(),
            write_and_sync: Duration::ZERO,
            started: Instant::now(),
        }
    }

    pub(crate) fn is_copying(&self) -> bool {
        self.status == CardStatus::Copying
    }

    pub(crate) fn copied(&self) -> u32 {
        self.counts.copied
    }

    pub(crate) fn failures(&self) -> &[FailedFile] {
        &self.failures
    }

    pub(crate) fn into_failures(self) -> Vec<FailedFile> {
        self.failures
    }

    pub(crate) fn finished_with_every_file_present(&self) -> bool {
        self.status == CardStatus::Done && self.failures.is_empty() && self.counts.missing == 0
    }

    pub(crate) fn rejection(&self) -> Option<&Problem> {
        match &self.status {
            CardStatus::Rejected(problem) | CardStatus::Failed(problem) => Some(problem),
            _ => None,
        }
    }

    pub(crate) fn has_problem_details(&self) -> bool {
        self.rejection().is_some() || !self.failures.is_empty()
    }

    pub(crate) fn problem_details(&self) -> Option<String> {
        match self.rejection() {
            Some(rejection) => rejection.detail.clone(),
            None => paragraphs_of(failure_paragraphs(&self.failures)),
        }
    }

    pub(crate) fn record_listing(&mut self, bytes_total: u64) {
        self.bytes_total = bytes_total;
        self.started = Instant::now();
    }

    pub(crate) fn record_progress(
        &mut self,
        files_done: u32,
        files_total: u32,
        bytes_done: u64,
        bytes_total: u64,
        counts: FileCounts,
    ) {
        self.counts = counts;
        self.files_done = files_done;
        self.files_total = files_total;
        self.bytes_done = bytes_done;
        self.bytes_total = bytes_total;
    }

    pub(crate) fn record_failure(&mut self, failure: FailedFile) {
        self.failures.push(failure);
    }

    pub(crate) fn record_timing(&mut self, timing: &FileTiming) {
        self.timing = self.timing + *timing;
        self.write_and_sync += timing.write + timing.durability;
    }

    pub(crate) fn finish(&mut self) {
        if self.is_copying() {
            self.status = match self.cancel_requested {
                true => CardStatus::Cancelled,
                false => CardStatus::Done,
            };
        }
    }

    pub(crate) fn progress(&self, now: Instant) -> CardProgress {
        let elapsed = now.saturating_duration_since(self.started);
        let rate = bytes_per_second(self.bytes_done, elapsed).filter(|_| self.is_copying());
        let left = rate.map(|rate| {
            Duration::from_secs_f64(self.bytes_total.saturating_sub(self.bytes_done) as f64 / rate)
        });
        CardProgress {
            card: self.card,
            name: self.name.clone(),
            speed: rate.map(speed_text).unwrap_or_default(),
            read_speed: speed_of(self.timing.bytes, self.timing.read),
            write_speed: speed_of(self.timing.bytes, self.write_and_sync),
            done: self.files_done,
            total: self.files_total,
            media: self.media.label().to_owned(),
            time_left: left.map(duration_text).unwrap_or_default(),
            problem: self.problem_text(),
            rejection: self.rejection().cloned(),
            lists_failures: self.counts_its_failures(),
            can_cancel: self.is_copying() && !self.cancel_requested,
        }
    }

    fn problem_text(&self) -> String {
        match &self.status {
            CardStatus::Removed => "removed".to_owned(),
            CardStatus::Cancelled => "cancelled".to_owned(),
            _ if self.counts_its_failures() => self.problem_counts(),
            CardStatus::Copying
            | CardStatus::Done
            | CardStatus::Rejected(_)
            | CardStatus::Failed(_) => String::new(),
        }
    }

    fn problem_counts(&self) -> String {
        let problems = FileCounts {
            failed: self.counts.failed,
            without_metadata: self.counts.without_metadata,
            ..FileCounts::default()
        };
        problems
            .non_zero()
            .map(|(number, what)| format!("{number} {what}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn counts_its_failures(&self) -> bool {
        matches!(self.status, CardStatus::Copying | CardStatus::Done) && !self.failures.is_empty()
    }
}

pub(crate) struct IngestSummary {
    pub(crate) outcome: String,
    pub(crate) cards: String,
}

pub(crate) fn summary_of(runs: &[CardRun]) -> IngestSummary {
    let count =
        |wanted: fn(&CardStatus) -> bool| runs.iter().filter(|run| wanted(&run.status)).count();
    let files = runs
        .iter()
        .fold(FileCounts::default(), |sum, run| sum + run.counts);
    let cards_with_problems = [
        (count(|status| *status == CardStatus::Removed), "removed"),
        (
            count(|status| *status == CardStatus::Cancelled),
            "cancelled",
        ),
        (
            count(|status| matches!(status, CardStatus::Rejected(_))),
            "not started",
        ),
    ];
    let failed_cards = count(|status| matches!(status, CardStatus::Failed(_)));
    let outcome = files
        .non_zero()
        .map(|(number, what)| format!("{} {what}", grouped_thousands(number as usize)))
        .chain(
            cards_with_problems
                .into_iter()
                .filter(|(number, _)| *number > 0)
                .map(|(number, what)| format!("{number} {what}")),
        )
        .chain((failed_cards > 0).then(|| counted(failed_cards, "failed card")))
        .collect::<Vec<_>>()
        .join(", ");
    IngestSummary {
        outcome,
        cards: counted(runs.len(), "card"),
    }
}

pub(crate) fn problem_details_of(runs: &[CardRun]) -> Option<String> {
    let rejections = runs.iter().filter_map(rejection_line);
    let failures = runs.iter().flat_map(|run| &run.failures);
    paragraphs_of(rejections.chain(failure_paragraphs(failures)).collect())
}

fn rejection_line(run: &CardRun) -> Option<String> {
    let problem = run.rejection()?;
    let reason = problem.detail.as_deref().unwrap_or(&problem.summary);
    Some(format!("{}: {reason}", run.name))
}

pub(super) fn failure_paragraphs<'a>(
    failures: impl IntoIterator<Item = &'a FailedFile>,
) -> Vec<String> {
    let mut remaining = failures.into_iter();
    let mut paragraphs: Vec<String> = remaining
        .by_ref()
        .take(MOST_FAILURES_LISTED)
        .map(|failure| format!("{}\n{}", failure.name, failure.reason))
        .collect();
    let unlisted = remaining.count();
    if unlisted > 0 {
        paragraphs.push(format!("and {} more", grouped_thousands(unlisted)));
    }
    paragraphs
}

pub(super) fn paragraphs_of(paragraphs: Vec<String>) -> Option<String> {
    (!paragraphs.is_empty()).then(|| paragraphs.join("\n\n"))
}

fn counted(number: usize, noun: &str) -> String {
    match number {
        1 => format!("1 {noun}"),
        _ => format!("{number} {noun}s"),
    }
}

fn bytes_per_second(bytes: u64, elapsed: Duration) -> Option<f64> {
    (bytes > 0 && !elapsed.is_zero()).then(|| bytes as f64 / elapsed.as_secs_f64())
}

fn speed_of(bytes: u64, elapsed: Duration) -> String {
    bytes_per_second(bytes, elapsed)
        .map(speed_text)
        .unwrap_or_default()
}

fn speed_text(rate: f64) -> String {
    format!("{:.0} MB/s", rate / 1e6)
}

fn duration_text(left: Duration) -> String {
    let seconds = left.as_secs_f64().ceil() as u64;
    match seconds / 3600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> CardRun {
        CardRun::starting(CardId(1), "NIKON D5", Media::Xqd)
    }

    #[test]
    fn shows_the_rate_and_the_time_left_from_the_bytes_copied() {
        let mut run = run();
        run.record_progress(10, 40, 1_000_000_000, 41_000_000_000, FileCounts::default());

        let progress = run.progress(run.started + Duration::from_secs(2));

        assert_eq!(progress.speed, "500 MB/s");
        assert_eq!(progress.time_left, "1:20");
        assert_eq!((progress.done, progress.total), (10, 40));
    }

    #[test]
    fn a_timed_card_shows_read_and_write_speeds_apart() {
        let mut run = run();
        let timing = FileTiming {
            bytes: 50_000_000,
            read: Duration::from_millis(500),
            write: Duration::from_millis(250),
            durability: Duration::from_millis(250),
            ..FileTiming::default()
        };

        run.record_timing(&timing);
        run.record_timing(&timing);

        let progress = run.progress(Instant::now());
        assert_eq!(progress.read_speed, "100 MB/s");
        assert_eq!(progress.write_speed, "100 MB/s");
    }

    #[test]
    fn a_cancelled_card_says_so_once_it_finishes() {
        let mut run = run();
        run.cancel_requested = true;
        run.finish();

        let progress = run.progress(Instant::now());

        assert_eq!(progress.problem, "cancelled");
        assert!(!progress.can_cancel && progress.speed.is_empty());
    }

    #[test]
    fn the_summary_counts_cards_files_and_problems() {
        let mut copied = run();
        let copied_and_failed = FileCounts {
            copied: 1_199,
            failed: 1,
            verified_from_cache: 3,
            ..FileCounts::default()
        };
        copied.record_progress(1_200, 1_200, 5, 5, copied_and_failed);
        copied.record_failure(FailedFile {
            name: "_DSC0001.NEF".into(),
            reason: "cannot read it".into(),
            copied_anyway: false,
        });
        copied.finish();
        let mut pulled = run();
        let there_already = FileCounts {
            already_there: 40,
            ..FileCounts::default()
        };
        pulled.record_progress(40, 90, 1, 2, there_already);
        pulled.status = CardStatus::Removed;

        let summary = summary_of(&[copied, pulled]);

        assert_eq!(
            summary.outcome,
            "1,199 copied, 40 already there, 1 failed, 3 verified from cache, 1 removed"
        );
        assert_eq!(summary.cards, "2 cards");
    }
}
