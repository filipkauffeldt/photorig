use photorig_meta::token_ranges;
use rune::Span;

use crate::state::MetadataTools;
use crate::theme::colors;

pub(super) fn token_underlines(metadata_tools: &MetadataTools, value: &str) -> Vec<Span> {
    token_ranges(value, metadata_tools.codes().set())
        .into_iter()
        .map(|range| Span::new(range.start, range.end).underline(colors().line_dim))
        .collect()
}
