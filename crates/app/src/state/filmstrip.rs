use std::ops::Range;

use rune::Tx;

use super::State;
use super::grid::RETAINED_VIEWPORTS;

pub(crate) const FILMSTRIP: &str = "filmstrip";

pub(crate) fn filmstrip_frame_key(index: usize) -> String {
    format!("s{index}")
}

impl State {
    pub(crate) fn show_filmstrip_positions(&self, positions: Range<usize>) {
        if positions.is_empty() {
            return;
        }
        let margin = positions.len() * RETAINED_VIEWPORTS;
        self.retain_thumbnails_around(positions, margin);
    }

    pub(crate) fn reveal_cursor_in_filmstrip(&self, transaction: &mut Tx) {
        let frame = filmstrip_frame_key(self.browsing.cursor());
        transaction.scroll_into_view_in(FILMSTRIP, frame);
    }
}
