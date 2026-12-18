use super::State;
use crate::theme::{size, space};

impl State {
    pub(crate) fn open_compare(&mut self) {
        if !self.browsing.show_compare() {
            return;
        }
        if let Some(pane) = self.browsing.pane_to_focus() {
            self.focus(pane);
        }
        self.load_loupe_window();
    }

    pub(crate) fn compare_pane_size(&self) -> [f32; 2] {
        compare_pane_size_in(
            self.window.stage_size(),
            self.browsing.compare_panes().len(),
        )
    }
}

pub(super) fn compare_pane_size_in(
    [stage_width, stage_height]: [f32; 2],
    pane_count: usize,
) -> [f32; 2] {
    let panes = pane_count.max(1) as f32;
    let gaps = (panes - 1.0) * size::GAP_X;
    let width = (stage_width - 2.0 * size::SHEET_PAD - gaps) / panes;
    let height = stage_height - 2.0 * space::L - size::CAPTION - size::CAPTION_GAP;
    [width.floor().max(0.0), height.max(0.0)]
}
