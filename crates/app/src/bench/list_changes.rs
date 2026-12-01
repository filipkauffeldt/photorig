use std::time::Instant;

use rune::{Key, Tx};

use super::harness::Harness;
use super::report::{median_and_worst, milliseconds};
use crate::error::AppError;
use crate::state::State;

const REPEATS: usize = 6;

pub(super) fn report(harness: &mut Harness) -> Result<(), AppError> {
    println!("\n## Changes to the photo list (CPU ms: handler, view, layout, paint)\n");
    harness.press(Key::Home);
    harness.render_frame()?;
    print_timing(harness, "tag the focused photo", |harness| {
        harness.press(Key::Text("t".into()))
    })?;
    print_timing(harness, "toggle the Tagged filter", |harness| {
        change(harness, |state, transaction| {
            state.filter.tagged_only = !state.filter.tagged_only;
            state.refresh_order(transaction);
        })
    })?;
    print_timing(harness, "toggle the sort order", |harness| {
        change(harness, State::toggle_sort)
    })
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
