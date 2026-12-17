use super::browsing::panes_to_compare;
use super::{State, ViewMode};
use crate::theme::{size, space};

impl State {
    pub(crate) fn open_compare(&mut self) {
        let Some(position) = self.browsing.order.position_of(self.browsing.cursor) else {
            return;
        };
        let selected = self.browsing.selection.in_order(&self.browsing.order);
        self.browsing.compare_panes =
            panes_to_compare(&selected, position, self.browsing.order.visible());
        self.browsing.view_mode = ViewMode::Compare { zoomed: false };
        if let Some(pane) = self.browsing.pane_to_focus() {
            self.focus(pane);
        }
        self.load_loupe_window();
    }

    pub(crate) fn compare_pane_size(&self) -> [f32; 2] {
        let panes = self.browsing.compare_panes.len().max(1) as f32;
        let gaps = (panes - 1.0) * size::GAP_X;
        let width = (self.stage_size[0] - 2.0 * size::SHEET_PAD - gaps) / panes;
        let height = self.stage_size[1] - 2.0 * space::L - size::CAPTION - size::CAPTION_GAP;
        [width.floor().max(0.0), height.max(0.0)]
    }
}
