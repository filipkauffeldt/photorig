use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use photorig_core::{CardId, FileCounts, ImageId, IngestEvent};
use photorig_ingest::{
    Card, CardOutcome, CardSummary, FileTypes, IngestFilters, IngestPlan, IngestSession, Layout,
    LockFilter, default_ledger_path, watch_cards,
};

const EVENT_QUEUE_LENGTH: usize = 64;
const CARD_POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, clap::ValueEnum)]
enum TypesArgument {
    All,
    Raw,
    Jpeg,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum LocksArgument {
    All,
    Locked,
    Unlocked,
}

#[derive(clap::Args)]
pub struct Args {
    #[arg(
        value_name = "CARD",
        required_unless_present = "watch",
        help = "Mounted cards or folders to ingest. They are never modified"
    )]
    cards: Vec<PathBuf>,
    #[arg(
        long = "dest",
        value_name = "DIR",
        required_unless_present = "watch",
        help = "Where the photos go"
    )]
    destination: Option<PathBuf>,
    #[arg(long, value_name = "DIR", help = "Write a second copy here")]
    backup: Option<PathBuf>,
    #[arg(long, help = "Read every written file back and compare hashes")]
    verify: bool,
    #[arg(
        long,
        default_value = "{date}",
        help = "Folder below the destination: {date} {date:%Y} {camera} {card} {seq} {filename}"
    )]
    folder_template: String,
    #[arg(
        long,
        default_value = "{filename}",
        help = "File name without extension, same variables; {seq:6} pads to 6 digits"
    )]
    name_template: String,
    #[arg(
        long,
        value_name = "NUMBER",
        help = "First {seq} number; without it numbering continues from the ledger"
    )]
    sequence_start: Option<u32>,
    #[arg(
        long = "ledger",
        value_name = "FILE",
        help = "Record of what has been ingested [default: in the user data folder]"
    )]
    ledger_path: Option<PathBuf>,
    #[arg(
        long,
        value_enum,
        default_value = "all",
        help = "Which file types to copy"
    )]
    types: TypesArgument,
    #[arg(
        long,
        value_enum,
        default_value = "all",
        help = "Which files to copy by the camera's protect flag"
    )]
    locks: LocksArgument,
    #[arg(
        long,
        help = "Copy only photos rated in the camera, or whose rating cannot be told"
    )]
    rated_only: bool,
    #[arg(long, help = "Copy files again even when the ledger lists them")]
    reingest: bool,
    #[arg(
        long,
        conflicts_with = "reingest",
        help = "Do not copy ingested files that are gone from the destination again"
    )]
    skip_missing: bool,
    #[arg(
        long,
        help = "Print a timing line per copied file and a summary at the end"
    )]
    timings: bool,
    #[arg(long, help = "Only report cards as they are inserted and removed")]
    watch: bool,
}

pub fn run(arguments: Args) -> Result<()> {
    if arguments.watch {
        return report_cards_until_interrupted();
    }
    let cards = open_cards(&arguments)?;
    let plan = build_plan(&arguments)?;
    let labels = card_labels(&cards);
    ingest_and_report(plan, cards, labels)
}

fn report_cards_until_interrupted() -> Result<()> {
    let (sender, events) = mpsc::sync_channel(EVENT_QUEUE_LENGTH);
    let _watcher = watch_cards(CARD_POLL_INTERVAL, sender);
    for event in events {
        match event {
            IngestEvent::CardDetected { card, label, mount } => {
                println!("detected {:08x} {label} at {}", card.0, mount.display());
            }
            IngestEvent::CardRemoved { card } => println!("removed {:08x}", card.0),
            _ => {}
        }
    }
    Ok(())
}

fn open_cards(arguments: &Args) -> Result<Vec<Card>> {
    let cards = arguments
        .cards
        .iter()
        .map(|path| Card::open(path))
        .collect::<Result<_, _>>()?;
    Ok(cards)
}

fn build_plan(arguments: &Args) -> Result<IngestPlan> {
    let destination = arguments
        .destination
        .clone()
        .context("--dest is required")?;
    let ledger_path = arguments
        .ledger_path
        .clone()
        .or_else(default_ledger_path)
        .context("no user data folder; pass --ledger")?;
    Ok(IngestPlan {
        backup: arguments.backup.clone(),
        layout: Layout::new(&arguments.folder_template, &arguments.name_template)?,
        verify: arguments.verify,
        first_sequence_number: arguments.sequence_start,
        filters: filters_of(arguments),
        record_timings: arguments.timings,
        ..IngestPlan::new(destination, ledger_path)
    })
}

fn filters_of(arguments: &Args) -> IngestFilters {
    IngestFilters {
        file_types: match arguments.types {
            TypesArgument::All => FileTypes::All,
            TypesArgument::Raw => FileTypes::Raw,
            TypesArgument::Jpeg => FileTypes::Jpeg,
        },
        lock: match arguments.locks {
            LocksArgument::All => LockFilter::All,
            LocksArgument::Locked => LockFilter::LockedOnly,
            LocksArgument::Unlocked => LockFilter::UnlockedOnly,
        },
        rated_only: arguments.rated_only,
        skip_ingested: !arguments.reingest,
        copy_missing: !arguments.skip_missing,
    }
}

fn card_labels(cards: &[Card]) -> HashMap<CardId, String> {
    cards
        .iter()
        .map(|card| (card.id(), card.label().to_owned()))
        .collect()
}

fn ingest_and_report(
    plan: IngestPlan,
    cards: Vec<Card>,
    labels: HashMap<CardId, String>,
) -> Result<()> {
    let started = Instant::now();
    let (sender, events) = mpsc::sync_channel(EVENT_QUEUE_LENGTH);
    let printer_labels = labels.clone();
    let printer = thread::spawn(move || print_events(events, &printer_labels, started));
    let record_timings = plan.record_timings;
    let mut session = IngestSession::start(plan, sender)?;
    let rejected = session.add_cards(cards);
    for rejection in &rejected {
        eprintln!("{}: {}", rejection.card.label(), rejection.reason);
    }
    let summaries = session.finish();
    printer.join().expect("printing events never panics");
    print_summaries(&summaries, &labels, started.elapsed(), record_timings);
    fail_unless_every_file_is_safe(&summaries, rejected.len())
}
fn print_events(events: Receiver<IngestEvent>, labels: &HashMap<CardId, String>, started: Instant) {
    let mut names = HashMap::new();
    for event in events {
        let seconds = started.elapsed().as_secs_f64();
        let line = describe_event(event, &mut names);
        if let Some((card, line)) = line {
            println!("{seconds:9.3}s  {}  {line}", label_of(labels, card));
        }
    }
}

fn describe_event(
    event: IngestEvent,
    names: &mut HashMap<ImageId, String>,
) -> Option<(CardId, String)> {
    let described = match event {
        IngestEvent::CardListed {
            card,
            files,
            total_bytes,
        } => {
            let count = files.len();
            names.extend(
                files
                    .into_iter()
                    .map(|(id, path)| (id, file_name_of(&path))),
            );
            let size = megabytes(total_bytes);
            (card, format!("listed    {count} files, {size:.1} MB"))
        }
        IngestEvent::HalfJoined {
            card, id, partner, ..
        } => {
            let name = names.get(&id).map_or("?", String::as_str);
            (card, format!("joined    {name} with {}", partner.display()))
        }
        IngestEvent::FileCopied {
            card,
            record,
            preview_jpeg,
        } => {
            let name = names.get(&record.id).map_or("?", String::as_str);
            let preview = preview_jpeg.map_or(0, |jpeg| jpeg.len() / 1000);
            let destination = record.path.display();
            (
                card,
                format!("copied    {name} -> {destination} (preview {preview} kB)"),
            )
        }
        IngestEvent::FileTimed { card, name, timing } => (
            card,
            format!(
                "timing    {name}: read {} | write+sync {} | verify {} | meta {}",
                megabytes_per_second_text(timing.bytes, timing.read),
                megabytes_per_second_text(timing.bytes, timing.write + timing.durability),
                milliseconds_text(timing.verify),
                milliseconds_text(timing.metadata),
            ),
        ),
        IngestEvent::FileSkipped { card, id, reason } => {
            let name = names.get(&id).map_or("?", String::as_str);
            (card, format!("skipped   {name}: {reason}"))
        }
        IngestEvent::FileFailed {
            card, id, error, ..
        } => {
            let line = match names.get(&id) {
                Some(name) => format!("FAILED    {name}: {error}"),
                None => format!("FAILED    {error}"),
            };
            (card, line)
        }
        IngestEvent::Progress {
            card,
            files_done,
            files_total,
            bytes_done,
            bytes_total,
            counts: _,
        } => {
            let done = megabytes(bytes_done);
            let total = megabytes(bytes_total);
            (
                card,
                format!("progress  {files_done} / {files_total}, {done:.0} / {total:.0} MB"),
            )
        }
        IngestEvent::MetadataSkipped { card, name, reason } => {
            (card, format!("metadata  {name} not applied: {reason}"))
        }
        IngestEvent::CardFinished { card } => (card, "finished".to_owned()),
        IngestEvent::CardRemoved { card } => (card, "REMOVED".to_owned()),
        IngestEvent::CardFailed { card } => (card, "FAILED".to_owned()),
        IngestEvent::CardDetected { .. } => return None,
    };
    Some(described)
}

fn print_summaries(
    summaries: &[CardSummary],
    labels: &HashMap<CardId, String>,
    elapsed: Duration,
    record_timings: bool,
) {
    println!();
    for summary in summaries {
        println!(
            "{}: {}, {}{}",
            label_of(labels, summary.card),
            outcome_name(summary.outcome),
            counts_text(summary.counts),
            throughput(summary.bytes_copied, summary.elapsed),
        );
    }
    let total_bytes = summaries.iter().map(|summary| summary.bytes_copied).sum();
    println!("total: {}", throughput(total_bytes, elapsed));
    let totals = summaries
        .iter()
        .map(|summary| summary.timing)
        .fold(photorig_core::FileTiming::default(), |sum, timing| {
            sum + timing
        });
    if record_timings && totals.bytes > 0 {
        println!(
            "timings: read {} | write+sync {} | verify {} total | meta {} total",
            megabytes_per_second_text(totals.bytes, totals.read),
            megabytes_per_second_text(totals.bytes, totals.write + totals.durability),
            milliseconds_text(totals.verify),
            milliseconds_text(totals.metadata),
        );
    }
}

fn counts_text(counts: FileCounts) -> String {
    counts
        .non_zero()
        .map(|(number, what)| format!("{number} {what}, "))
        .collect()
}

fn megabytes_per_second_text(bytes: u64, elapsed: Duration) -> String {
    match elapsed.as_secs_f64() > 0.0 {
        true => format!("{:.0} MB/s", bytes as f64 / elapsed.as_secs_f64() / 1e6),
        false => "- MB/s".to_owned(),
    }
}

fn milliseconds_text(elapsed: Duration) -> String {
    format!("{:.0} ms", elapsed.as_secs_f64() * 1e3)
}

fn fail_unless_every_file_is_safe(summaries: &[CardSummary], rejected_count: usize) -> Result<()> {
    let failed_files: u32 = summaries.iter().map(|summary| summary.counts.failed).sum();
    let unfinished_cards = summaries
        .iter()
        .filter(|summary| summary.outcome != CardOutcome::Completed)
        .count()
        + rejected_count;
    if failed_files > 0 || unfinished_cards > 0 {
        bail!("failed files: {failed_files}, incomplete cards: {unfinished_cards}");
    }
    Ok(())
}

fn throughput(bytes: u64, elapsed: Duration) -> String {
    let size = megabytes(bytes);
    let seconds = elapsed.as_secs_f64();
    let rate = size / seconds.max(f64::EPSILON);
    format!("{size:.1} MB in {seconds:.2} s ({rate:.1} MB/s)")
}

fn outcome_name(outcome: CardOutcome) -> &'static str {
    match outcome {
        CardOutcome::Completed => "completed",
        CardOutcome::Cancelled => "cancelled",
        CardOutcome::Removed => "removed",
        CardOutcome::Failed => "failed",
    }
}

fn label_of(labels: &HashMap<CardId, String>, card: CardId) -> &str {
    labels.get(&card).map_or("?", String::as_str)
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}
