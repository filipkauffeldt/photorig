use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::Key;

use super::harness::Harness;
use super::process_memory::{self, PeakWatch};
use super::report::{median_and_worst, milliseconds};
use super::rust_heap;
use crate::error::AppError;
use crate::options::Options;
use crate::state::State;
use crate::thumbnails_per_row::ThumbnailsPerRow;

const STEPS_THROUGH_SINGLE_VIEW: usize = 50;
const ZOOMED_STEPS: usize = 5;
const FLICK_INTERVAL: Duration = Duration::from_millis(125);
const SETTLING_FRAMES: usize = 30;
const PANNING_FRAMES: usize = 30;
const FRAMES_IN_EACH_FOLDER: usize = 180;
const LONGEST_INGEST: Duration = Duration::from_secs(1200);
const MOST_SWEEP_FRAMES: usize = 20_000;
const PHOTO_WITH_NEIGHBOURS_ON_BOTH_SIDES: usize = 2;
const BYTES_PER_PIXEL: u64 = 4;
const BYTES_PER_MEGABYTE: u64 = 1024 * 1024;

const SCENARIOS: [&str; 11] = [
    "empty",
    "grid",
    "grid-largest",
    "grid-sweep",
    "single-fit",
    "single-flick",
    "single-zoom",
    "compare-2",
    "compare-4",
    "ingest",
    "folder-switch",
];

struct Step {
    peak_before: u64,
    watch: PeakWatch,
}

impl Step {
    fn start() -> Self {
        rust_heap::restart_peak();
        Self {
            peak_before: process_memory::read().peak_resident,
            watch: PeakWatch::start(),
        }
    }

    fn restart(&mut self) {
        let finished = std::mem::replace(self, Step::start());
        finished.watch.highest();
    }
}

pub(super) fn run(options: &Options, scenario: &str) -> Result<(), AppError> {
    if scenario == "header" {
        print_header();
        return Ok(());
    }
    let (mut harness, _) = Harness::open(options)?;
    let mut step = Step::start();
    let notes = play(&mut harness, scenario, options, &mut step)?;
    settle(&mut harness)?;
    print_row(&harness, scenario, &notes, step);
    Ok(())
}

fn print_header() {
    println!(
        "| scenario | memory settled | peak (in the step) | private | Rust heap (peak) | C heap in use | free in malloc arenas | settled after malloc_trim | thumbnails held | loupe screen + full | image atlas | notes |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|");
}

fn play(
    harness: &mut Harness,
    scenario: &str,
    options: &Options,
    step: &mut Step,
) -> Result<String, AppError> {
    match scenario {
        "empty" => Ok(String::new()),
        "grid" => show_the_grid(harness),
        "grid-largest" => show_the_grid_at_its_largest(harness),
        "grid-sweep" => sweep_the_grid_end_to_end(harness),
        "single-fit" => step_through_single_view(harness, step),
        "single-flick" => flick_through_single_view(harness, step),
        "single-zoom" => zoom_single_view(harness, step),
        "compare-2" => compare(harness, 2, step),
        "compare-4" => compare(harness, 4, step),
        "ingest" => ingest(harness, options),
        "folder-switch" => switch_folders(harness, options),
        _ => Err(AppError::UnknownMemoryScenario {
            name: scenario.to_owned(),
            known: SCENARIOS.join(", "),
        }),
    }
}

fn settle(harness: &mut Harness) -> Result<(), AppError> {
    harness.run_paced(SETTLING_FRAMES, |_, _| {})?;
    Ok(())
}

fn show_the_grid(harness: &mut Harness) -> Result<String, AppError> {
    harness.render_frame()?;
    let waited = wait_for_thumbnails(harness)?;
    let state = harness.state();
    Ok(format!(
        "{} photos, {} columns of {:.0} pt at {}x, {} px thumbnails, ready in {waited:.0} ms",
        state.photos.image_count(),
        state.grid_layout().columns,
        state.grid_layout().cell_width,
        state.window.display_scale().max(1.0),
        state.grid_thumbnail_edge(),
    ))
}

fn wait_for_thumbnails(harness: &mut Harness) -> Result<f64, AppError> {
    harness.wait_until("thumbnails", |state| {
        state.loader.thumbnails_outstanding() == 0
    })
}

fn show_the_grid_at_its_largest(harness: &mut Harness) -> Result<String, AppError> {
    show_the_grid(harness)?;
    harness.runtime.update(|state, transaction| {
        state.resize_thumbnails(
            ThumbnailsPerRow::new(ThumbnailsPerRow::FEWEST),
            None,
            transaction,
        );
    });
    show_the_grid(harness)
}

fn sweep_the_grid_end_to_end(harness: &mut Harness) -> Result<String, AppError> {
    show_the_grid(harness)?;
    let row_height = harness.state().grid_layout().row_height;
    let mut frames = 0;
    while has_rows_below_the_view(harness.state()) && frames < MOST_SWEEP_FRAMES {
        harness.scroll_grid(row_height);
        harness.render_frame()?;
        frames += 1;
    }
    wait_for_thumbnails(harness)?;
    let decoded = harness.state().loader.thumbnail_stats().decoded;
    Ok(format!(
        "{frames} frames, one row each; {decoded} thumbnails decoded"
    ))
}

fn has_rows_below_the_view(state: &State) -> bool {
    state.browsing.grid().visible_positions().end < state.photos.image_count()
}

fn start_the_step_from_the_grid(harness: &mut Harness, step: &mut Step) -> Result<(), AppError> {
    show_the_grid(harness)?;
    settle(harness)?;
    step.restart();
    Ok(())
}

fn open_single_view(harness: &mut Harness, step: &mut Step) -> Result<f64, AppError> {
    start_the_step_from_the_grid(harness, step)?;
    harness.jump_to(PHOTO_WITH_NEIGHBOURS_ON_BOTH_SIDES);
    harness.press(Key::Enter);
    harness.render_frame()?;
    harness.wait_until(
        "the single view's neighbours",
        State::every_loupe_image_holds_what_it_asked_for,
    )
}

fn step_through_single_view(harness: &mut Harness, step: &mut Step) -> Result<String, AppError> {
    let opened = open_single_view(harness, step)?;
    let (mut until_shown, mut until_settled) = (Vec::new(), Vec::new());
    for _ in 0..STEPS_THROUGH_SINGLE_VIEW {
        let started = Instant::now();
        harness.press(Key::Right);
        harness.render_frame()?;
        harness.wait_until("the current photo", current_photo_shows_a_picture)?;
        until_shown.push(milliseconds(started.elapsed()));
        harness.wait_until(
            "the current photo settled",
            State::current_photo_holds_what_it_asked_for,
        )?;
        until_settled.push(milliseconds(started.elapsed()));
        harness.wait_until(
            "the single view's neighbours",
            State::every_loupe_image_holds_what_it_asked_for,
        )?;
    }
    Ok(format!(
        "opened in {opened:.0} ms; next photo shown: {} ms, settled: {} ms",
        median_and_worst(&until_shown),
        median_and_worst(&until_settled)
    ))
}

fn flick_through_single_view(harness: &mut Harness, step: &mut Step) -> Result<String, AppError> {
    open_single_view(harness, step)?;
    for _ in 0..STEPS_THROUGH_SINGLE_VIEW {
        let started = Instant::now();
        harness.press(Key::Right);
        while started.elapsed() < FLICK_INTERVAL {
            harness.render_frame()?;
        }
    }
    let caught_up = harness.wait_until(
        "the single view's neighbours",
        State::every_loupe_image_holds_what_it_asked_for,
    )?;
    Ok(format!(
        "{STEPS_THROUGH_SINGLE_VIEW} photos, one every {} ms; caught up {caught_up:.0} ms after the last",
        FLICK_INTERVAL.as_millis()
    ))
}

fn zoom_single_view(harness: &mut Harness, step: &mut Step) -> Result<String, AppError> {
    open_single_view(harness, step)?;
    let started = Instant::now();
    harness.press(Key::Text("z".into()));
    harness.render_frame()?;
    harness.wait_until(
        "the zoomed photo",
        State::current_photo_holds_what_it_asked_for,
    )?;
    let zoomed = milliseconds(started.elapsed());
    harness.run_paced(PANNING_FRAMES, |harness, _| harness.scroll_grid(20.0))?;
    let drawn_in_full = full_resolution_pixels_are_drawn(harness);
    let mut until_settled = Vec::new();
    for _ in 0..ZOOMED_STEPS {
        let started = Instant::now();
        harness.press(Key::Right);
        harness.render_frame()?;
        harness.wait_until(
            "the next zoomed photo",
            State::current_photo_holds_what_it_asked_for,
        )?;
        until_settled.push(milliseconds(started.elapsed()));
        harness.wait_until(
            "the single view's neighbours",
            State::every_loupe_image_holds_what_it_asked_for,
        )?;
    }
    Ok(format!(
        "zoomed in {zoomed:.0} ms; full picture drawn: {drawn_in_full}; next zoomed photo settled: {} ms",
        median_and_worst(&until_settled)
    ))
}

fn full_resolution_pixels_are_drawn(harness: &Harness) -> bool {
    let state = harness.state();
    state
        .loupe
        .images
        .get(&state.browsing.cursor())
        .is_some_and(|image| harness.runtime.images.has_slot(&image.textures.full, 0))
}

fn compare(harness: &mut Harness, panes: usize, step: &mut Step) -> Result<String, AppError> {
    start_the_step_from_the_grid(harness, step)?;
    harness.runtime.update(move |state, transaction| {
        transaction.instant();
        if let (Some(first), Some(last)) = (
            state.browsing.order().get(0),
            state.browsing.order().get(panes - 1),
        ) {
            state.select(first);
            state.extend_selection_to(last);
        }
    });
    harness.press(Key::Text("v".into()));
    harness.render_frame()?;
    let shown = harness.wait_until("every pane's picture", every_loupe_image_shows_a_picture)?;
    Ok(format!(
        "{} panes shown in {shown:.0} ms",
        harness.state().browsing.compare_panes().len()
    ))
}

fn ingest(harness: &mut Harness, options: &Options) -> Result<String, AppError> {
    let Some(destination) = options.ingest_destination.clone() else {
        return Err(AppError::NoIngestToMeasure);
    };
    harness.runtime.update(move |state, _| {
        state.ingest.options.destination = Some(destination);
    });
    harness.wait_until("the card survey", |state| {
        state.ingest.can_start(
            state.metadata_tools.active_template_file.as_deref(),
            &state.settings.code_replacement_files,
        )
    })?;
    let started = Instant::now();
    harness
        .runtime
        .update(|state, transaction| state.start_ingest(transaction));
    harness.wait_at_most(LONGEST_INGEST, "the ingest", |state| {
        !state.ingest.runs.is_empty() && state.ingest.is_idle()
    })?;
    let copied = milliseconds(started.elapsed());
    wait_for_thumbnails(harness)?;
    Ok(format!(
        "{} photos ingested in {:.1} s",
        harness.state().photos.image_count(),
        copied / 1000.0
    ))
}

fn switch_folders(harness: &mut Harness, options: &Options) -> Result<String, AppError> {
    let Some(second) = options.second_folder.clone() else {
        return Err(AppError::NoSecondFolderToMeasure);
    };
    show_the_grid(harness)?;
    harness.run_paced(FRAMES_IN_EACH_FOLDER, |_, _| {})?;
    let memory_in_the_first = megabytes(process_memory::read().resident);
    open_folder(harness, second);
    show_the_grid(harness)?;
    harness.run_paced(FRAMES_IN_EACH_FOLDER, |_, _| {})?;
    Ok(format!(
        "{memory_in_the_first} in the first folder, now {} photos",
        harness.state().photos.image_count()
    ))
}

fn open_folder(harness: &mut Harness, folder: PathBuf) {
    harness
        .runtime
        .update(move |state, transaction| state.open_folder(&folder, transaction));
}

fn current_photo_shows_a_picture(state: &State) -> bool {
    state
        .loupe
        .images
        .get(&state.browsing.cursor())
        .is_some_and(|image| image.textures.screen.size().0 > 0)
}

fn every_loupe_image_shows_a_picture(state: &State) -> bool {
    state
        .loupe
        .images
        .values()
        .all(|image| image.textures.screen.size().0 > 0)
}

fn print_row(harness: &Harness, scenario: &str, notes: &str, step: Step) {
    let state = harness.state();
    let settled = process_memory::read();
    let peak_in_the_step = step.watch.highest();
    let peak = format!(
        "{} ({})",
        megabytes(step.peak_before.max(peak_in_the_step)),
        megabytes(peak_in_the_step)
    );
    let rust_heap = rust_heap::read().map_or("n/a".into(), |heap| {
        format!("{} ({})", megabytes(heap.current), megabytes(heap.peak))
    });
    let c_heap = process_memory::c_heap();
    process_memory::return_free_memory_to_the_system();
    let after_trim = match c_heap {
        Some(_) => megabytes(process_memory::read().resident),
        None => "n/a".into(),
    };
    let thumbnails = state.thumbnails.usage();
    let (screen, full) = loupe_pixel_bytes(state);
    let pages = &harness.runtime.images.pages;
    let atlas_bytes: u64 = pages.iter().map(|page| page.pixel_bytes() as u64).sum();
    println!(
        "| {scenario} | {} | {peak} | {} | {rust_heap} | {} | {} | {after_trim} | {} / {} | {} + {} | {} pages / {} | {notes}{} |",
        megabytes(settled.resident),
        megabytes(settled.private),
        c_heap
            .as_ref()
            .map_or("n/a".into(), |heap| megabytes(heap.in_use)),
        c_heap
            .as_ref()
            .map_or("n/a".into(), |heap| megabytes(heap.free_in_arenas)),
        thumbnails.textures,
        megabytes(thumbnails.bytes as u64),
        megabytes(screen),
        megabytes(full),
        pages.len(),
        megabytes(atlas_bytes),
        build_features(),
    );
}

fn build_features() -> &'static str {
    match (cfg!(feature = "turbojpeg"), cfg!(feature = "count-heap")) {
        (true, true) => ", turbojpeg, count-heap",
        (true, false) => ", turbojpeg",
        (false, true) => ", count-heap",
        (false, false) => "",
    }
}

fn loupe_pixel_bytes(state: &State) -> (u64, u64) {
    state
        .loupe
        .images
        .values()
        .fold((0, 0), |(screen, full), image| {
            (
                screen + pixel_bytes(image.textures.screen.size()),
                full + pixel_bytes(image.textures.full.size()),
            )
        })
}

fn pixel_bytes((width, height): (u32, u32)) -> u64 {
    u64::from(width) * u64::from(height) * BYTES_PER_PIXEL
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes / BYTES_PER_MEGABYTE)
}
