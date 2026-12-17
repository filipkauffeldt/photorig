use std::time::Instant;

use rune::{Key, Tx};

use super::harness::Harness;
use super::report::{median_and_worst, milliseconds, percentile};
use crate::error::AppError;
use crate::state::{LibraryCounts, State, TagOption};

const REPEATS: usize = 6;
const RECOUNTS: usize = 50;

pub(super) fn report(harness: &mut Harness) -> Result<(), AppError> {
    println!("\n## Changes to the photo list (CPU ms: handler, view, layout, paint)\n");
    harness.press(Key::Home);
    harness.render_frame()?;
    print_timing(harness, "tag the focused photo", |harness| {
        harness.press(Key::Text("t".into()))
    })?;
    print_timing(harness, "toggle the Tagged filter", |harness| {
        change(harness, |state, transaction| {
            state.filter.marks.toggle_tag(TagOption::Untagged);
            state.refresh_order(transaction);
        })
    })?;
    print_timing(harness, "toggle the sort order", |harness| {
        change(harness, State::toggle_sort)
    })?;
    print_recount(harness);
    Ok(())
}

fn print_recount(harness: &Harness) {
    let state = harness.state();
    let mut times = Vec::new();
    for _ in 0..RECOUNTS {
        let started = Instant::now();
        let counts = LibraryCounts::of(
            &state.photos.records,
            &state.photos.placeholders,
            &state.filter,
            &state.metadata,
            &state.uploads,
            &state.settings.saved_filters,
        );
        times.push(milliseconds(started.elapsed()));
        std::hint::black_box(counts);
    }
    println!(
        "recount of every photo (once per change, not per frame): median {:.3} ms, max {:.3} ms",
        percentile(&times, 0.5),
        percentile(&times, 1.0)
    );
}

fn change(harness: &mut Harness, apply: impl FnOnce(&mut State, &mut Tx) + Send + 'static) {
    harness.runtime.update(move |state, transaction| {
        transaction.instant();
        apply(state, transaction);
    });
}

fn print_timing(
    harness: &mut Harness,
    action: &str,
    mut act: impl FnMut(&mut Harness),
) -> Result<(), AppError> {
    let mut times = Vec::new();
    for _ in 0..REPEATS {
        let started = Instant::now();
        act(harness);
        let handled = milliseconds(started.elapsed());
        times.push(handled + harness.render_frame()?.cpu);
    }
    println!("{action}: {}", median_and_worst(&times));
    Ok(())
}
