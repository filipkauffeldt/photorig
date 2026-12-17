use rune::Key;

use super::harness::Harness;
use super::report::{kilobytes_resident, megabytes, reset_peak_memory, resident_memory};
use crate::error::AppError;
use crate::state::State;

const BYTES_PER_PIXEL: usize = 4;
const PHOTO_WITH_NEIGHBOURS_ON_BOTH_SIDES: usize = 2;

pub(super) fn report(harness: &mut Harness) -> Result<(), AppError> {
    println!("\n## Memory zoomed to 100 %\n");
    println!(
        "| view | RSS in the grid before | RSS settled | peak RSS from the grid | peak RSS while zooming in | full-resolution pixels held | previews held |"
    );
    println!("|---|---|---|---|---|---|---|");
    return_to_the_grid(harness)?;
    report_single_view_zoomed(harness)?;
    for panes in [2, 4] {
        return_to_the_grid(harness)?;
        report_compare_zoomed(harness, panes)?;
    }
    return_to_the_grid(harness)
}

fn return_to_the_grid(harness: &mut Harness) -> Result<(), AppError> {
    harness.press(Key::Text("g".into()));
    harness.render_frame()?;
    harness.wait_until("the loupe released", |state| state.loupe.images.is_empty())?;
    Ok(())
}

fn report_single_view_zoomed(harness: &mut Harness) -> Result<(), AppError> {
    let before = start_measuring();
    harness.jump_to(PHOTO_WITH_NEIGHBOURS_ON_BOTH_SIDES);
    harness.press(Key::Text("e".into()));
    harness.render_frame()?;
    harness.wait_until(
        "the single view's neighbours",
        State::every_loupe_image_holds_what_it_asked_for,
    )?;
    let peak_from_the_grid = start_measuring_the_zoom();
    harness.press(Key::Text("z".into()));
    harness.render_frame()?;
    harness.wait_until(
        "the single view's neighbours",
        State::every_loupe_image_holds_what_it_asked_for,
    )?;
    print_row(harness, "single view", &before, peak_from_the_grid);
    Ok(())
}

fn report_compare_zoomed(harness: &mut Harness, panes: usize) -> Result<(), AppError> {
    let before = start_measuring();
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
    harness.wait_until("every pane's preview", every_loupe_image_has_a_preview)?;
    let peak_from_the_grid = start_measuring_the_zoom();
    harness.press(Key::Text("z".into()));
    harness.render_frame()?;
    harness.wait_until(
        "every pane's detail",
        State::every_pane_holds_the_detail_it_shows,
    )?;
    let view = format!(
        "compare, {} panes",
        harness.state().browsing.compare_panes().len()
    );
    print_row(harness, &view, &before, peak_from_the_grid);
    Ok(())
}

fn start_measuring() -> String {
    let before = resident_memory("VmRSS:");
    reset_peak_memory();
    before
}

fn start_measuring_the_zoom() -> u64 {
    let peak_from_the_grid = kilobytes_resident("VmHWM:");
    reset_peak_memory();
    peak_from_the_grid
}

fn every_loupe_image_has_a_preview(state: &State) -> bool {
    state
        .loupe
        .images
        .values()
        .all(|image| image.textures.screen.size().0 > 0)
}

fn print_row(harness: &Harness, view: &str, before: &str, peak_before_zooming: u64) {
    let images = harness.state().loupe.images.values();
    let (full, screen) = images.fold((0, 0), |(full, screen), image| {
        (
            full + pixel_bytes(image.textures.full.size()),
            screen + pixel_bytes(image.textures.screen.size()),
        )
    });
    let peak_while_zooming = kilobytes_resident("VmHWM:");
    let peak_from_the_grid = peak_while_zooming.max(peak_before_zooming);
    println!(
        "| {view} | {before} | {} | {} MB | {} MB | {:.0} MB | {:.0} MB |",
        resident_memory("VmRSS:"),
        peak_from_the_grid / 1024,
        peak_while_zooming / 1024,
        megabytes(full),
        megabytes(screen),
    );
}

fn pixel_bytes((width, height): (u32, u32)) -> usize {
    width as usize * height as usize * BYTES_PER_PIXEL
}
