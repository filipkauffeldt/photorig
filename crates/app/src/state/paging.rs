use photorig_core::Action;
use rune::Tx;

use super::{State, ViewMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CursorMove {
    Jump,
    Extend,
}

impl State {
    pub(crate) fn go_to(
        &mut self,
        action: Action,
        target: usize,
        how: CursorMove,
        transaction: &mut Tx,
    ) {
        match (self.turns_a_grid_page(action), how) {
            (true, _) => self.turn_grid_page(target, how, transaction),
            (false, CursorMove::Jump) => self.move_cursor(target, transaction),
            (false, CursorMove::Extend) => self.extend_cursor(target, transaction),
        }
    }

    pub(super) fn page_target_in_grid(&self, forward: bool) -> Option<usize> {
        let layout = self.grid_layout();
        let rows_per_page = (self.browsing.grid().height() / layout.row_height)
            .floor()
            .max(1.0) as usize;
        self.browsing.order().photo_page_away(
            self.browsing.cursor(),
            layout.columns,
            rows_per_page,
            forward,
        )
    }

    fn turns_a_grid_page(&self, action: Action) -> bool {
        self.browsing.view_mode() == ViewMode::Grid
            && matches!(action, Action::NextPage | Action::PrevPage)
    }

    fn turn_grid_page(&mut self, target: usize, how: CursorMove, transaction: &mut Tx) {
        let place_on_screen = self.cursor_place_on_screen();
        match how {
            CursorMove::Jump => self.select(target),
            CursorMove::Extend => self.extend_selection_to(target),
        }
        if let Some(place) = place_on_screen {
            self.keep_place_in_grid(place.taken_by(target), transaction);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::state::tests::five_column_state;

    #[test]
    fn a_page_reaches_the_last_photo_when_a_full_page_would_overshoot() {
        let mut state = five_column_state(12);
        let three_rows = 3.0 * state.grid_layout().row_height;
        state.browsing.stage_grid_height(three_rows);

        assert_eq!(state.page_target_in_grid(true), Some(11));
        state.select(11);
        assert_eq!(state.page_target_in_grid(false), Some(0));
    }
}
