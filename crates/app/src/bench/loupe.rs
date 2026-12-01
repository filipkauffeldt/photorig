use std::time::Instant;

use rune::Key;

use super::harness::Harness;
use super::report::{
    median_and_worst, megabytes, milliseconds, print_memory_header, print_memory_row,
};
use crate::error::AppError;
use crate::state::State;

pub(super) fn report(harness: &mut Harness) -> Result<(), AppError> {
    println!("\n## Single view (ms from key press to a finished frame)\n");
    report_first_open(harness)?;
    report_prefetched_steps(harness)?;
    report_cold_jumps(harness)?;
    report_zoom(harness)?;
    report_memory(harness);
    Ok(())
}

fn current_is_full(state: &State) -> bool {
    state
        .loupe
        .images
        .get(&state.cursor)
        .is_some_and(|image| image.full_size.is_some())
}

fn current_has_a_picture(state: &State) -> bool {
    state
        .loupe
        .images
        .get(&state.cursor)
        .is_some_and(|image| image.textures.screen.size() != (0, 0))
}

fn neighbours_are_full(state: &State) -> bool {
    state
        .loupe
        .images
        .values()
        .all(|image| image.full_size.is_some())
}

fn wait_for_neighbours(harness: &mut Harness) -> Result<f64, AppError> {
    harness.wait_until("prefetched neighbours", neighbours_are_full)
}

fn report_first_open(harness: &mut Harness) -> Result<(), AppError> {
    harness.press(Key::Home);
    harness.render_frame()?;
    harness.wait_until("thumbnails before opening", |state| {
        state.loader.thumbnails_outstanding() == 0
    })?;
    harness.press(Key::Enter);
    harness.render_frame()?;
    let open = harness.wait_until("the first full image", current_is_full)?;
    println!("first open, nothing cached, until full resolution: {open:.0}");
    wait_for_neighbours(harness)?;
    println!(
        "redrawing the unchanged single view: {:.0} (the adapter's floor)",
        harness.median_idle_gpu_time()?
    );
    Ok(())
}

fn report_prefetched_steps(harness: &mut Harness) -> Result<(), AppError> {
    let mut steps = Vec::new();
    let mut full_in_first_frame = 0;
    for _ in 0..8 {
        wait_for_neighbours(harness)?;
        let started = Instant::now();
        harness.press(Key::Right);
        harness.render_frame()?;
        steps.push(milliseconds(started.elapsed()));
        full_in_first_frame += usize::from(current_is_full(harness.state()));
    }
    println!(
        "next image, prefetched: {} ({full_in_first_frame}/8 showed full resolution in that first frame)",
        median_and_worst(&steps)
    );
    Ok(())
}

fn report_cold_jumps(harness: &mut Harness) -> Result<(), AppError> {
    let (mut first_frames, mut previews, mut fulls) = (Vec::new(), Vec::new(), Vec::new());
    let image_count = harness.state().image_count();
    for jump in 1..=5 {
        wait_for_neighbours(harness)?;
        let index = (harness.state().cursor + 3 + jump * 97) % image_count;
        let started = Instant::now();
        harness.runtime.update(move |state, transaction| {
            transaction.instant();
            state.select(index);
        });
        harness.render_frame()?;
        first_frames.push(milliseconds(started.elapsed()));
        harness.wait_until("a preview", current_has_a_picture)?;
        previews.push(milliseconds(started.elapsed()));
        harness.wait_until("a full image", current_is_full)?;
        fulls.push(milliseconds(started.elapsed()));
    }
    println!(
        "jump, cold: first frame (preview if ready, else empty): {}",
        median_and_worst(&first_frames)
    );
    println!(
        "jump, cold: preview on screen: {}",
        median_and_worst(&previews)
    );
    println!(
        "jump, cold: full resolution on screen: {}",
        median_and_worst(&fulls)
    );
    Ok(())
}

fn report_zoom(harness: &mut Harness) -> Result<(), AppError> {
    let (mut zooms, mut pans) = (Vec::new(), Vec::new());
    for _ in 0..4 {
        harness.press(Key::Right);
        harness.render_frame()?;
        wait_for_neighbours(harness)?;
        let started = Instant::now();
        harness.press(Key::Text("z".into()));
        harness.render_frame()?;
        zooms.push(milliseconds(started.elapsed()));
        let panning = harness.run_paced(30, |harness, _| harness.scroll_grid(20.0))?;
        pans.extend(panning.times.iter().map(|time| time.cpu + time.gpu));
        harness.press(Key::Text("z".into()));
        harness.render_frame()?;
    }
    println!("zoom to 100%: {}", median_and_worst(&zooms));
    println!("panning at 100%, per frame: {}", median_and_worst(&pans));
    Ok(())
}

fn report_memory(harness: &Harness) {
    print_memory_header("Memory in the single view");
    print_memory_row(harness, "single view open");
    let decoded_bytes: usize = harness
        .state()
        .loupe
        .images
        .values()
        .flat_map(|image| [image.textures.screen.size(), image.textures.full.size()])
        .map(|(width, height)| width as usize * height as usize * 4)
        .sum();
    println!(
        "\nsingle-view images held: {} ({:.0} MB of decoded pixels)",
        harness.state().loupe.images.len(),
        megabytes(decoded_bytes)
    );
}
