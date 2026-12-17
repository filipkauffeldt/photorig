use super::{Browsing, Order, Selection};

const MOST_SUMMARIZED_PHOTOS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::state) enum Travel {
    Forward,
    Backward,
}

impl Browsing {
    pub(crate) fn focused_index(&self) -> Option<usize> {
        self.order.contains(self.cursor).then_some(self.cursor)
    }

    pub(crate) fn action_targets(&self) -> Vec<usize> {
        let selected = self.selection.in_order(&self.order);
        let acts_on_cursor = self.is_compare() || selected.is_empty();
        match acts_on_cursor {
            true => self.focused_index().into_iter().collect(),
            false => selected,
        }
    }

    pub(crate) fn has_several_selected(&self) -> bool {
        !self.is_compare() && self.selection.len() > 1
    }

    pub(crate) fn has_too_many_selected_to_summarize(&self) -> bool {
        self.has_several_selected() && self.selection.len() > MOST_SUMMARIZED_PHOTOS
    }

    pub(crate) fn leave_the_cursor_to_the_user(&mut self) {
        self.cursor_follows_the_first_photo = false;
        self.cursor_follows_arrivals = false;
    }

    pub(in crate::state) fn rests_untouched_on_the_first_photo(&self) -> bool {
        self.cursor_follows_the_first_photo
            && self.order.first() == Some(self.cursor)
            && self.selection.len() <= 1
    }

    pub(in crate::state) fn cursor_belonging_to(
        &self,
        selection: &Selection,
        cursor: usize,
    ) -> usize {
        if self.is_compare() {
            return cursor;
        }
        selection
            .member_nearest(cursor, &self.order)
            .unwrap_or(cursor)
    }

    pub(in crate::state) fn cursor_and_selection_kept_visible(
        &self,
        previous: &Order,
    ) -> (usize, Selection) {
        let mut selection = self.selection.clone();
        selection.retain_visible(&self.order);
        if self.order.contains(self.cursor) {
            let came_back_into_view = !previous.contains(self.cursor);
            if came_back_into_view && selection.is_empty() {
                selection = Selection::only(self.cursor);
            }
            return (self.cursor, selection);
        }
        let Some(survivor) = self.order.nearest_survivor(previous, self.cursor) else {
            return (self.cursor, selection);
        };
        if selection.is_empty() {
            selection = Selection::only(survivor);
        }
        (survivor, selection)
    }

    pub(in crate::state) fn note_travel_to(&mut self, cursor: usize) {
        if cursor != self.cursor {
            let from = self.order.position_of(self.cursor).unwrap_or(0);
            let to = self.order.position_of(cursor).unwrap_or(0);
            self.travel = if to > from {
                Travel::Forward
            } else {
                Travel::Backward
            };
        }
    }
}
