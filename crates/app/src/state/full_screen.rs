use rune::{Tx, WindowPlacement};

use super::State;

impl State {
    pub(crate) fn toggle_full_screen(&mut self, transaction: &mut Tx) {
        self.ask_for_full_screen(!self.window.full_screen, transaction);
    }

    pub(crate) fn leave_full_screen(&mut self, transaction: &mut Tx) -> bool {
        let leaves = self.window.full_screen && !self.has_a_menu_open();
        if leaves {
            self.ask_for_full_screen(false, transaction);
        }
        leaves
    }

    pub(crate) fn note_window_placement(&mut self, placement: WindowPlacement) {
        self.window.full_screen = placement.full_screen;
    }

    fn ask_for_full_screen(&mut self, full_screen: bool, transaction: &mut Tx) {
        self.window.full_screen = full_screen;
        transaction.set_full_screen(full_screen);
    }

    fn has_a_menu_open(&self) -> bool {
        self.photo_menu.is_some()
            || self.folder_menu.is_some()
            || self.metadata_tools.template_menu().is_some()
            || self.sort_menu_open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::five_column_state;

    fn placement(full_screen: bool) -> WindowPlacement {
        WindowPlacement {
            full_screen,
            ..WindowPlacement::default()
        }
    }

    #[test]
    fn follows_the_window_when_it_leaves_full_screen_on_its_own() {
        let mut state = five_column_state(3);
        state.toggle_full_screen(&mut Tx::default());

        state.note_window_placement(placement(false));

        assert!(!state.window.full_screen);
        state.note_window_placement(placement(true));
        assert!(state.window.full_screen);
    }

    #[test]
    fn stays_in_full_screen_while_a_menu_takes_escape() {
        let mut state = five_column_state(3);
        state.toggle_full_screen(&mut Tx::default());
        state.sort_menu_open = true;

        assert!(!state.leave_full_screen(&mut Tx::default()));
        assert!(state.window.full_screen);
    }
}
