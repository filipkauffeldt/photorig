use super::{Browsing, ViewMode};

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

impl Browsing {
    pub(crate) fn compare_panes(&self) -> &[usize] {
        &self.compare_panes
    }

    pub(in crate::state) fn show_compare(&mut self) -> bool {
        let Some(position) = self.order.position_of(self.cursor) else {
            return false;
        };
        let selected = self.selection.in_order(&self.order);
        self.compare_panes = panes_to_compare(&selected, position, self.order.visible());
        self.view_mode = ViewMode::Compare { zoomed: false };
        true
    }

    pub(in crate::state) fn restore_compare_panes(&mut self, panes: Vec<usize>) {
        self.compare_panes = panes;
    }

    pub(in crate::state) fn neighbouring_pane(&self, step: isize) -> Option<usize> {
        let active = self
            .compare_panes
            .iter()
            .position(|&index| index == self.cursor)?;
        let last = self.compare_panes.len() - 1;
        let next = active.saturating_add_signed(step).min(last);
        Some(self.compare_panes[next])
    }

    pub(in crate::state) fn drop_hidden_panes(&mut self) {
        let shown: Vec<bool> = self
            .compare_panes
            .iter()
            .map(|&index| self.order.contains(index))
            .collect();
        self.zoom.keep_spots_of_panes(&shown);
        self.compare_panes
            .retain(|&index| self.order.contains(index));
    }

    pub(in crate::state) fn pane_to_focus(&self) -> Option<usize> {
        match self.compare_panes.contains(&self.cursor) {
            true => None,
            false => self.compare_panes.first().copied(),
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
