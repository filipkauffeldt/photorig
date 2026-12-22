use super::{Browsing, Order, Selection};

const MOST_SUMMARIZED_PHOTOS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::state) enum Travel {
    Forward,
    Backward,
}

pub(in crate::state) struct Reordering {
    pub(in crate::state) previous: Order,
    pub(in crate::state) cursor: usize,
    pub(in crate::state) selection: Selection,
}

impl Browsing {
    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    pub(crate) fn order(&self) -> &Order {
        &self.order
    }

    pub(crate) fn selection(&self) -> &Selection {
        &self.selection
    }

    pub(in crate::state) fn travel(&self) -> Travel {
        self.travel
    }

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

    pub(in crate::state) fn cursor_follows_the_first_photo(&self) -> bool {
        self.cursor_follows_the_first_photo
    }

    pub(in crate::state) fn awaits_arrivals_at_the_top(&self) -> bool {
        self.cursor_follows_arrivals && self.grid.is_at_the_top()
    }

    pub(in crate::state) fn follow_arrivals(&mut self) {
        self.cursor_follows_arrivals = true;
    }

    pub(crate) fn leave_the_cursor_to_the_user(&mut self) {
        self.cursor_follows_the_first_photo = false;
        self.cursor_follows_arrivals = false;
    }

    pub(in crate::state) fn shows_the_untouched_top(&self) -> bool {
        self.cursor_follows_the_first_photo && self.grid.is_at_the_top()
    }

    pub(in crate::state) fn rests_untouched_on_the_first_photo(&self) -> bool {
        self.shows_the_untouched_top()
            && self.order.first() == Some(self.cursor)
            && self.selection.len() <= 1
    }

    pub(in crate::state) fn start_at_the_first_photo_of(&mut self, order: Order) {
        self.cursor_follows_the_first_photo = true;
        self.cursor = order.first().unwrap_or(0);
        self.selection = match order.first() {
            Some(first) => Selection::only(first),
            None => Selection::default(),
        };
        self.order = order;
    }

    // The caller adopts these only after saving the open field, which belongs to the old cursor.
    pub(in crate::state) fn show_in_order(&mut self, order: Order) -> Reordering {
        let previous = std::mem::replace(&mut self.order, order);
        let (cursor, selection) = self.cursor_and_selection_kept_visible(&previous);
        Reordering {
            previous,
            cursor,
            selection,
        }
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

    pub(in crate::state) fn is_already_at(&self, cursor: usize, selection: &Selection) -> bool {
        cursor == self.cursor && selection.has_same_members(&self.selection)
    }

    pub(in crate::state) fn move_to(&mut self, cursor: usize, selection: Selection) {
        self.note_travel_to(cursor);
        self.cursor = cursor;
        self.selection = selection;
    }

    fn cursor_and_selection_kept_visible(&self, previous: &Order) -> (usize, Selection) {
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

    fn note_travel_to(&mut self, cursor: usize) {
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
