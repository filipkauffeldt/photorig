use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rune::Key;

use super::harness::Harness;
use super::report::{median_and_worst, megabytes, milliseconds};
use crate::allocator;
use crate::error::AppError;
use crate::options::Options;
use crate::settings::ThumbnailsPerRow;
use crate::state::State;

const STEPS_THROUGH_SINGLE_VIEW: usize = 50;
const FLICK_INTERVAL: Duration = Duration::from_millis(125);
const SETTLING_FRAMES: usize = 30;
const LONGEST_INGEST: Duration = Duration::from_secs(1200);
const PHOTO_WITH_NEIGHBOURS_ON_BOTH_SIDES: usize = 2;
const BYTES_PER_PIXEL: usize = 4;

static PEAK_BEFORE_THE_STEP: AtomicU64 = AtomicU64::new(0);

pub(super) fn print_header() {
    println!(
        "| scenario | RSS settled | peak RSS (in the step) | RSS after malloc_trim | anon / file RSS | Rust heap (peak) | C heap in use | free in malloc arenas | thumbnails held | loupe screen + full | image atlas | histograms + ingest previews | notes |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
}

pub(super) fn run(options: &Options, scenario: &str) -> Result<(), AppError> {
    if scenario == "header" {
        print_header();
        return Ok(());
    }
    let (mut harness, _) = Harness::open(options)?;
    let notes = play(&mut harness, scenario, options)?;
    settle(&mut harness)?;
    print_row(&harness, scenario, &notes);
    Ok(())
}

fn play(harness: &mut Harness, scenario: &str, options: &Options) -> Result<String, AppError> {
    match scenario {
        "empty" => Ok(String::new()),
        "grid" => show_the_grid(harness),
        "grid-largest" => show_the_grid_at_its_largest(harness),
        "grid-sweep" => sweep_the_grid_end_to_end(harness),
        "single-fit" => step_through_single_view(harness),
        "single-flick" => flick_through_single_view(harness),
        "single-zoom" => zoom_single_view(harness),
        "compare-2" => compare(harness, 2),
        "compare-4" => compare(harness, 4),
        "ingest" => ingest(harness, options),
        "folder-switch" => switch_folders(harness),
        _ => Err(AppError::UnknownMemoryScenario {
            name: scenario.to_owned(),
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
        state.image_count(),
        state.grid_layout().columns,
        state.grid_layout().cell_width,
        state.grid.display_scale,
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
    while harness.state().grid.visible_positions.end < harness.state().image_count()
        && frames < 20_000
    {
        harness.scroll_grid(row_height);
        harness.render_frame()?;
        frames += 1;
    }
    wait_for_thumbnails(harness)?;
    let stats = harness.state().loader.thumbnail_stats();
    Ok(format!(
        "{frames} frames, one row each; {} thumbnails decoded",
        stats.decoded
    ))
}

fn start_the_step_from_the_grid(harness: &mut Harness) -> Result<(), AppError> {
    show_the_grid(harness)?;
    settle(harness)?;
    PEAK_BEFORE_THE_STEP.store(kilobytes("VmHWM:"), Ordering::Relaxed);
    std::fs::write("/proc/self/clear_refs", "5").ok();
    allocator::restart_rust_heap_peak();
    Ok(())
}

fn open_single_view(harness: &mut Harness) -> Result<f64, AppError> {
    start_the_step_from_the_grid(harness)?;
    harness.jump_to(PHOTO_WITH_NEIGHBOURS_ON_BOTH_SIDES);
    harness.press(Key::Enter);
    harness.render_frame()?;
    harness.wait_until("the single view's neighbours", every_loupe_image_is_settled)
}

fn step_through_single_view(harness: &mut Harness) -> Result<String, AppError> {
    let opened = open_single_view(harness)?;
    let (mut until_shown, mut until_settled) = (Vec::new(), Vec::new());
    for _ in 0..STEPS_THROUGH_SINGLE_VIEW {
        let started = Instant::now();
        harness.press(Key::Right);
        harness.render_frame()?;
        harness.wait_until("the current photo", current_is_shown)?;
        until_shown.push(milliseconds(started.elapsed()));
        harness.wait_until("the current photo settled", current_is_settled)?;
        until_settled.push(milliseconds(started.elapsed()));
        harness.wait_until("the single view's neighbours", every_loupe_image_is_settled)?;
    }
    Ok(format!(
        "opened in {opened:.0} ms; next photo shown: {} ms, at its final resolution: {} ms",
        median_and_worst(&until_shown),
        median_and_worst(&until_settled)
    ))
}

fn flick_through_single_view(harness: &mut Harness) -> Result<String, AppError> {
    open_single_view(harness)?;
    for _ in 0..STEPS_THROUGH_SINGLE_VIEW {
        let started = Instant::now();
        harness.press(Key::Right);
        while started.elapsed() < FLICK_INTERVAL {
            harness.render_frame()?;
        }
    }
    let caught_up =
        harness.wait_until("the single view's neighbours", every_loupe_image_is_settled)?;
    Ok(format!(
        "{STEPS_THROUGH_SINGLE_VIEW} photos, one every {} ms; caught up {caught_up:.0} ms after the last",
        FLICK_INTERVAL.as_millis()
    ))
}

fn zoom_single_view(harness: &mut Harness) -> Result<String, AppError> {
    open_single_view(harness)?;
    let started = Instant::now();
    harness.press(Key::Text("z".into()));
    harness.render_frame()?;
    harness.wait_until("the zoomed photo in full", current_is_settled)?;
    let zoomed = milliseconds(started.elapsed());
    harness.run_paced(30, |harness, _| harness.scroll_grid(20.0))?;
    let drawn_in_full = full_picture_is_in_the_atlas(harness);
    let mut until_full = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        harness.press(Key::Right);
        harness.render_frame()?;
        harness.wait_until("the next zoomed photo in full", current_is_settled)?;
        until_full.push(milliseconds(started.elapsed()));
        harness.wait_until("the single view's neighbours", every_loupe_image_is_settled)?;
    }
    Ok(format!(
        "zoomed in {zoomed:.0} ms; full picture drawn: {drawn_in_full}; next zoomed photo in full: {} ms",
        median_and_worst(&until_full)
    ))
}

fn full_picture_is_in_the_atlas(harness: &Harness) -> bool {
    let state = harness.state();
    state
        .loupe
        .images
        .get(&state.cursor)
        .is_some_and(|image| harness.runtime.images.has_slot(&image.textures.full, 0))
}

fn compare(harness: &mut Harness, panes: usize) -> Result<String, AppError> {
    start_the_step_from_the_grid(harness)?;
    harness.runtime.update(move |state, transaction| {
        transaction.instant();
        if let (Some(first), Some(last)) = (state.order.get(0), state.order.get(panes - 1)) {
            state.select(first);
            state.extend_selection_to(last);
        }
    });
    harness.press(Key::Text("v".into()));
    harness.render_frame()?;
    let shown = harness.wait_until("every pane's picture", every_loupe_image_has_a_picture)?;
    Ok(format!(
        "{} panes shown in {shown:.0} ms",
        harness.state().compare_panes.len()
    ))
}

fn switch_folders(harness: &mut Harness) -> Result<String, AppError> {
    show_the_grid(harness)?;
    harness.run_paced(180, |_, _| {})?;
    let Some(second) = std::env::var_os("CULL_BENCH_SECOND_FOLDER") else {
        return Err(AppError::NoSecondFolderToMeasure);
    };
    let heap_in_the_first = rust_heap_usage();
    let second = std::path::PathBuf::from(second);
    harness
        .runtime
        .update(move |state, transaction| state.open_folder(&second, transaction));
    show_the_grid(harness)?;
    harness.run_paced(180, |_, _| {})?;
    Ok(format!(
        "Rust heap in the first folder {heap_in_the_first}, now {} photos",
        harness.state().image_count()
    ))
}

fn ingest(harness: &mut Harness, options: &Options) -> Result<String, AppError> {
    let Some(destination) = options.ingest_destination.clone() else {
        return Err(AppError::NoIngestToMeasure);
    };
    harness.runtime.update(move |state, _| {
        state.settings.ingest.destination = Some(destination);
    });
    harness.wait_until("the card survey", State::can_start_ingest)?;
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
        harness.state().image_count(),
        copied / 1000.0
    ))
}

fn current_is_shown(state: &State) -> bool {
    state
        .loupe
        .images
        .get(&state.cursor)
        .is_some_and(|image| image.textures.screen.size().0 > 0)
}

fn current_is_settled(state: &State) -> bool {
    state
        .loupe
        .images
        .get(&state.cursor)
        .is_some_and(|image| image.has_what_it_asked_for())
}

fn every_loupe_image_is_settled(state: &State) -> bool {
    state
        .loupe
        .images
        .values()
        .all(|image| image.has_what_it_asked_for())
}

fn every_loupe_image_has_a_picture(state: &State) -> bool {
    state
        .loupe
        .images
        .values()
        .all(|image| image.textures.screen.size().0 > 0)
}

fn print_row(harness: &Harness, scenario: &str, notes: &str) {
    let state = harness.state();
    let settled = kilobytes("VmRSS:");
    let peak_in_the_step = kilobytes("VmHWM:");
    let peak = match PEAK_BEFORE_THE_STEP.load(Ordering::Relaxed) {
        0 => mb(peak_in_the_step),
        before => format!(
            "{} ({})",
            mb(before.max(peak_in_the_step)),
            mb(peak_in_the_step)
        ),
    };
    let anonymous = kilobytes("RssAnon:");
    let files = kilobytes("RssFile:");
    let rust_heap = rust_heap_usage();
    let c_heap = allocator::c_heap();
    allocator::return_free_memory_to_the_system();
    let after_trim = kilobytes("VmRSS:");
    let thumbnails = state.thumbnails.usage();
    let (screen, full) = loupe_pixel_bytes(state);
    let pages = &harness.runtime.images.pages;
    let atlas_bytes: usize = pages.iter().map(|page| page.pixel_bytes()).sum();
    let small_caches = state.histogram_bytes() + state.loader.offered_preview_bytes();
    println!(
        "| {scenario} | {} | {} | {} | {} / {} | {rust_heap} | {} | {} | {} / {:.0} MB | {:.0} + {:.0} MB | {} pages / {:.0} MB | {:.1} MB | {notes} (allocator {}) |",
        mb(settled),
        peak,
        mb(after_trim),
        mb(anonymous),
        mb(files),
        c_heap.as_ref().map_or("n/a".into(), |heap| format!(
            "{:.0} MB ({:.0} MB own mappings)",
            megabytes(heap.in_use),
            megabytes(heap.own_mappings)
        )),
        c_heap.as_ref().map_or("n/a".into(), |heap| format!(
            "{:.0} MB",
            megabytes(heap.free_in_arenas)
        )),
        thumbnails.textures,
        megabytes(thumbnails.bytes),
        megabytes(screen),
        megabytes(full),
        pages.len(),
        megabytes(atlas_bytes),
        megabytes(small_caches),
        allocator::NAME,
    );
}

fn rust_heap_usage() -> String {
    match allocator::rust_heap() {
        Some(heap) => format!(
            "{:.0} MB ({:.0} MB)",
            megabytes(heap.current),
            megabytes(heap.peak)
        ),
        None => "n/a".into(),
    }
}

fn loupe_pixel_bytes(state: &State) -> (usize, usize) {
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

fn pixel_bytes((width, height): (u32, u32)) -> usize {
    width as usize * height as usize * BYTES_PER_PIXEL
}

fn mb(kilobytes: u64) -> String {
    format!("{} MB", kilobytes / 1024)
}

fn kilobytes(field: &str) -> u64 {
    let reading = || {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find_map(|line| line.strip_prefix(field))?;
        line.split_whitespace().next()?.parse().ok()
    };
    reading().unwrap_or(0)
}
