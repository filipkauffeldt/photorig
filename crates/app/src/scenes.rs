use cull_core::{Action, ColorLabel, Rating};
use rune::Tx;

use crate::state::State;

type Scene = (&'static str, fn(&mut State));

pub(crate) const SCENES: &[Scene] = &[
    ("marked", show_marked_grid),
    ("single", show_single_view),
    ("tab", show_grid_without_panels),
    ("zoom", show_zoomed_single_view),
];

fn show_marked_grid(state: &mut State) {
    let labels = [
        ColorLabel::Red,
        ColorLabel::Green,
        ColorLabel::Yellow,
        ColorLabel::Blue,
        ColorLabel::Purple,
    ];
    for (index, record) in state.records.iter_mut().enumerate().take(21) {
        record.tagged = index % 5 == 0 || index == 2;
        record.rating = Rating(if index % 2 == 0 {
            (index % 5 + 1) as u8
        } else {
            0
        });
        record.label = (index % 4 == 2).then(|| labels[index / 4 % labels.len()]);
    }
    state.copying = 21..25;
    state.select(2);
}

fn show_single_view(state: &mut State) {
    show_marked_grid(state);
    state.open_single_view();
}

fn show_grid_without_panels(state: &mut State) {
    show_marked_grid(state);
    state.panels_visible = false;
}

fn show_zoomed_single_view(state: &mut State) {
    state.select(2);
    state.open_single_view();
    state.apply(Action::ZoomToggle, &mut Tx::default());
}
