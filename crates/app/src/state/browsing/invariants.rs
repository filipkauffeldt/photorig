use super::Browsing;

impl Browsing {
    pub(in crate::state) fn check_invariants(&self, photo_count: usize) {
        self.check_the_order_lists_listed_photos_once(photo_count);
        self.check_the_cursor_points_at_a_listed_photo(photo_count);
        self.check_the_selection_holds_visible_photos(photo_count);
        self.check_single_view_focuses_a_visible_photo();
        self.check_compare_panes_hold_listed_photos(photo_count);
        self.check_compare_view_shows_visible_photos();
    }

    fn check_the_order_lists_listed_photos_once(&self, listed_count: usize) {
        check_each_photo_is_listed_and_appears_once(self.order.visible(), listed_count);
        check_each_photo_is_listed_and_appears_once(self.order.grid(), listed_count);
    }

    fn check_the_cursor_points_at_a_listed_photo(&self, photo_count: usize) {
        debug_assert!(
            self.cursor < photo_count || (photo_count == 0 && self.cursor == 0),
            "the cursor is a listed photo index, or zero in an empty library"
        );
    }

    fn check_the_selection_holds_visible_photos(&self, photo_count: usize) {
        for member in self.selection.members() {
            debug_assert!(
                member < photo_count,
                "every selected photo is a listed photo"
            );
            debug_assert!(
                self.order.contains(member),
                "every selected photo is visible in the current order"
            );
        }
        debug_assert!(
            self.selection.anchor() < photo_count
                || (photo_count == 0 && self.selection.anchor() == 0),
            "the selection anchor is a listed photo index, or zero in an empty library"
        );
    }

    fn check_single_view_focuses_a_visible_photo(&self) {
        if !self.is_single_view() {
            return;
        }
        debug_assert!(
            self.focused_index().is_some(),
            "single view always focuses a photo visible in the current order"
        );
    }

    fn check_compare_panes_hold_listed_photos(&self, photo_count: usize) {
        for (pane, &photo) in self.compare_panes.iter().enumerate() {
            debug_assert!(
                photo < photo_count,
                "every compare pane holds a listed photo"
            );
            debug_assert!(
                !self.compare_panes[..pane].contains(&photo),
                "compare view shows each photo in at most one pane"
            );
        }
    }

    fn check_compare_view_shows_visible_photos(&self) {
        if !self.is_compare() {
            return;
        }
        debug_assert!(
            !self.compare_panes.is_empty(),
            "compare view always shows at least one pane"
        );
        for &photo in &self.compare_panes {
            debug_assert!(
                self.order.contains(photo),
                "every compare pane shows a photo visible in the current order"
            );
        }
    }
}

fn check_each_photo_is_listed_and_appears_once(photos: &[usize], listed_count: usize) {
    let mut listed = vec![false; listed_count];
    for &photo in photos {
        debug_assert!(
            photo < listed_count,
            "every photo in the order is a listed photo"
        );
        debug_assert!(!listed[photo], "the order lists each photo at most once");
        listed[photo] = true;
    }
}

#[cfg(test)]
mod tests {
    use rune::Tx;

    use crate::state::tests::five_column_state;
    use crate::state::{MarkFilter, Order, Photos, Selection, ViewMode};

    #[test]
    #[should_panic(expected = "every photo in the order is a listed photo")]
    fn check_invariants_rejects_an_order_of_photos_that_are_no_longer_listed() {
        let mut state = five_column_state(3);
        state.photos = Photos::listing(&[]);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the order lists each photo at most once")]
    fn check_invariants_rejects_an_order_that_lists_a_photo_twice() {
        let mut state = five_column_state(3);
        state.browsing.order = Order::showing(vec![1, 1], state.photos.image_count());

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the cursor is a listed photo index")]
    fn check_invariants_rejects_a_cursor_beyond_the_last_photo() {
        let mut state = five_column_state(3);
        state.browsing.cursor = 999;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every selected photo is a listed photo")]
    fn check_invariants_rejects_a_selection_of_an_unlisted_photo() {
        let mut state = five_column_state(3);
        state.browsing.selection = Selection::of_members_and_anchor([9], 9);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every selected photo is visible in the current order")]
    fn check_invariants_rejects_a_selection_of_a_photo_the_order_does_not_show() {
        let mut state = five_column_state(3);
        state.change_mark_filter(MarkFilter::toggle_tagged_only, &mut Tx::default());
        state.browsing.selection = Selection::of_members_and_anchor([0], 0);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the selection anchor is a listed photo index")]
    fn check_invariants_rejects_a_selection_anchor_beyond_the_last_photo() {
        let mut state = five_column_state(3);
        state.browsing.selection = Selection::of_members_and_anchor(Vec::new(), 999);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "single view always focuses a photo visible in the current order")]
    fn check_invariants_rejects_single_view_without_a_visible_photo() {
        let mut state = five_column_state(3);
        state.browsing.cursor = 2;
        state.browsing.view_mode = ViewMode::Single { zoomed: false };
        state.browsing.selection = Selection::default();
        state.browsing.order = Order::showing(vec![0, 1], state.photos.image_count());

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every compare pane holds a listed photo")]
    fn check_invariants_rejects_a_compare_pane_holding_an_unlisted_photo() {
        let mut state = five_column_state(3);
        state.browsing.compare_panes = vec![9];

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "compare view shows each photo in at most one pane")]
    fn check_invariants_rejects_compare_view_showing_one_photo_twice() {
        let mut state = five_column_state(3);
        state.browsing.compare_panes = vec![1, 1];

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "compare view always shows at least one pane")]
    fn check_invariants_rejects_compare_view_without_any_pane() {
        let mut state = five_column_state(3);
        state.browsing.view_mode = ViewMode::Compare { zoomed: false };
        state.browsing.compare_panes = Vec::new();

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every compare pane shows a photo visible in the current order")]
    fn check_invariants_rejects_a_compare_pane_the_order_does_not_show() {
        let mut state = five_column_state(3);
        state.browsing.view_mode = ViewMode::Compare { zoomed: false };
        state.browsing.order = Order::showing(vec![0, 1], state.photos.image_count());
        state.browsing.compare_panes = vec![2];

        state.check_invariants();
    }
}
