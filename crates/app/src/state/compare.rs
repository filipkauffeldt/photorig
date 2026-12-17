use super::{State, ViewMode};
use crate::theme::{size, space};

const FEWEST_PANES: usize = 2;
const MOST_PANES: usize = 4;

fn panes_to_compare(selected: &[usize], cursor_position: usize, visible: &[usize]) -> Vec<usize> {
    if selected.len() >= FEWEST_PANES {
        let cursor_among_selected = visible
            .get(cursor_position)
            .and_then(|cursor| selected.iter().position(|index| index == cursor))
            .unwrap_or(0);
        return window_around(selected, cursor_among_selected, MOST_PANES);
    }
    window_around(visible, cursor_position, FEWEST_PANES)
}

fn window_around(indices: &[usize], position: usize, most: usize) -> Vec<usize> {
    let length = most.min(indices.len());
    let start = position.min(indices.len() - length);
    indices[start..start + length].to_vec()
}

impl State {
    pub(crate) fn open_compare(&mut self) {
        let Some(position) = self.browsing.order.position_of(self.browsing.cursor) else {
            return;
        };
        let selected = self.browsing.selection.in_order(&self.browsing.order);
        self.browsing.compare_panes =
            panes_to_compare(&selected, position, self.browsing.order.visible());
        self.browsing.view_mode = ViewMode::Compare { zoomed: false };
        if !self.browsing.compare_panes.contains(&self.browsing.cursor) {
            self.focus(self.browsing.compare_panes[0]);
        }
        self.load_loupe_window();
    }

    pub(super) fn neighbouring_pane(&self, step: isize) -> Option<usize> {
        let active = self
            .browsing
            .compare_panes
            .iter()
            .position(|&index| index == self.browsing.cursor)?;
        let last = self.browsing.compare_panes.len() - 1;
        let next = active.saturating_add_signed(step).min(last);
        Some(self.browsing.compare_panes[next])
    }

    pub(crate) fn compare_pane_size(&self) -> [f32; 2] {
        let panes = self.browsing.compare_panes.len().max(1) as f32;
        let gaps = (panes - 1.0) * size::GAP_X;
        let width = (self.stage_size[0] - 2.0 * size::SHEET_PAD - gaps) / panes;
        let height = self.stage_size[1] - 2.0 * space::L - size::CAPTION - size::CAPTION_GAP;
        [width.floor().max(0.0), height.max(0.0)]
    }

    pub(super) fn drop_hidden_panes(&mut self) {
        let shown: Vec<bool> = self
            .browsing
            .compare_panes
            .iter()
            .map(|&index| self.browsing.order.contains(index))
            .collect();
        self.browsing.zoom.keep_spots_of_panes(&shown);
        self.browsing
            .compare_panes
            .retain(|&index| self.browsing.order.contains(index));
        if !self.browsing.compare_panes.contains(&self.browsing.cursor)
            && let Some(&first) = self.browsing.compare_panes.first()
        {
            self.focus(first);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VISIBLE: [usize; 8] = [10, 11, 12, 13, 14, 15, 16, 17];

    #[test]
    fn compares_the_selection_up_to_four_around_the_cursor() {
        assert_eq!(panes_to_compare(&[11, 14], 4, &VISIBLE), [11, 14]);
        assert_eq!(
            panes_to_compare(&[10, 11, 12, 13, 14, 15], 5, &VISIBLE),
            [12, 13, 14, 15]
        );
    }

    #[test]
    fn pairs_a_lone_photo_with_its_neighbour() {
        assert_eq!(panes_to_compare(&[12], 2, &VISIBLE), [12, 13]);
        assert_eq!(panes_to_compare(&[], 7, &VISIBLE), [16, 17]);
        assert_eq!(panes_to_compare(&[], 0, &[3]), [3]);
    }
}
