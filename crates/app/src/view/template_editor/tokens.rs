use photorig_meta::token_ranges;
use rune::Span;

use crate::state::State;
use crate::theme::colors;

pub(super) fn token_underlines(state: &State, value: &str) -> Vec<Span> {
    token_ranges(value, state.metadata_tools.codes().set().delimiter())
        .into_iter()
        .map(|range| Span::new(range.start, range.end).underline(colors().line_dim))
        .collect()
}
