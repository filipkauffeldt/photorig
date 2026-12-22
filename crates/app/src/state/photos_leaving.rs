use rune::Tx;

use super::{State, ViewMode};

impl State {
    pub(super) fn withdraw_photos_at(&mut self, indices: &[usize], transaction: &mut Tx) {
        if indices.is_empty() {
            return;
        }
        let place = self.place_to_keep_while_refreshing();
        for &index in indices {
            self.forget_what_was_shown_of(index);
            self.photos.withdraw(index);
        }
        self.reorder(transaction);
        if let Some(place) = place {
            self.keep_place_in_grid(place, transaction);
        }
        if self.browsing.view_mode() == ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
        self.restart_the_batch_waiting_for_opens(transaction);
        self.show_current_photo_in_inspector();
    }
}
