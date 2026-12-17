mod decode_cost;
mod harness;
mod list_changes;
mod loupe;
mod memory;
mod process_memory;
mod report;
mod rust_heap;
mod zoom_memory;

use rune::Key;

use crate::error::AppError;
use crate::options::Options;
use harness::{Frames, Harness};
use report::{milliseconds, print_memory_header, print_memory_row, print_scroll_header};

const FRAMES_PER_SCENARIO: usize = 240;

pub(crate) fn run_memory_scenario(options: &Options, scenario: &str) -> Result<(), AppError> {
    memory::run(options, scenario)
}

pub(crate) fn run(options: &Options) -> Result<(), AppError> {
    let (mut harness, startup) = Harness::start(options)?;
    report::print_environment(&harness, options);
    report::print_startup(&startup, &harness);
    report_grid_at_rest(&mut harness)?;
    report_scrolling(&mut harness)?;
    report_sweep_of_every_row(&mut harness)?;
    list_changes::report(&mut harness)?;
    loupe::report(&mut harness)?;
    zoom_memory::report(&mut harness)?;
    decode_cost::report(options)
}

fn report_grid_at_rest(harness: &mut Harness) -> Result<(), AppError> {
    print_memory_header("Memory");
    print_memory_row(harness, "grid at rest");
    let redraw = harness.median_idle_gpu_time()?;
    println!("\nredrawing the unchanged grid: gpu {redraw:.1} ms (the adapter's floor)");
    Ok(())
}

fn report_scrolling(harness: &mut Harness) -> Result<(), AppError> {
    let row_height = harness.state().grid_layout().row_height;
    print_scroll_header();
    report::print_scroll_row("slow, 8 pt", &scroll_by(harness, 8.0)?);
    report::print_scroll_row("fast, 60 pt", &scroll_by(harness, 60.0)?);
    report::print_scroll_row("fling, 2 rows", &fling(harness, row_height * 2.0)?);
    report::print_scroll_row("jump anywhere every 12th", &jump_around(harness)?);
    let catch_up = harness.wait_until("thumbnails after jumps", |state| {
        state.loader.thumbnails_outstanding() == 0
    })?;
    report::print_scroll_row("arrow down every 2nd", &hold_arrow_down(harness)?);
    println!("\nthumbnails caught up {catch_up:.0} ms after the last jump");
    print_memory_header("Memory after scrolling");
    print_memory_row(harness, "after the runs above");
    Ok(())
}

fn scroll_by(harness: &mut Harness, points: f32) -> Result<Frames, AppError> {
    harness.run_paced(FRAMES_PER_SCENARIO, |harness, _| {
        harness.scroll_grid(points)
    })
}

fn fling(harness: &mut Harness, points: f32) -> Result<Frames, AppError> {
    let first_before = harness.state().browsing.grid().visible_positions().start;
    let frames = scroll_by(harness, points)?;
    let visible = &harness.state().browsing.grid().visible_positions();
    if visible.start <= first_before && visible.end != harness.state().photos.image_count() {
        return Err(AppError::GridDidNotScroll);
    }
    Ok(frames)
}

fn jump_around(harness: &mut Harness) -> Result<Frames, AppError> {
    let image_count = harness.state().photos.image_count();
    harness.run_paced(FRAMES_PER_SCENARIO, |harness, frame| {
        if frame % 12 == 0 {
            harness.jump_to((frame / 12 * 7919) % image_count);
        }
    })
}

fn hold_arrow_down(harness: &mut Harness) -> Result<Frames, AppError> {
    harness.run_paced(FRAMES_PER_SCENARIO, |harness, frame| {
        if frame % 2 == 0 {
            harness.press(Key::Down);
        }
    })
}

fn report_sweep_of_every_row(harness: &mut Harness) -> Result<(), AppError> {
    let row_height = harness.state().grid_layout().row_height;
    harness.press(Key::Home);
    harness.render_frame()?;
    let mut frames = 0;
    while harness.state().browsing.grid().visible_positions().end
        < harness.state().photos.image_count()
        && frames < 20_000
    {
        harness.scroll_grid(row_height * 3.0);
        harness.render_frame()?;
        frames += 1;
    }
    harness.wait_until("thumbnails after the sweep", |state| {
        state.loader.thumbnails_outstanding() == 0
    })?;
    print_memory_row(
        harness,
        &format!("swept all rows ({frames} unpaced frames)"),
    );
    let stats = harness.state().loader.thumbnail_stats();
    println!(
        "\nthumbnails decoded: {} ({} failed), mean {:.2} ms each on a worker",
        stats.decoded,
        stats.failed,
        milliseconds(stats.mean_decode_time)
    );
    Ok(())
}
