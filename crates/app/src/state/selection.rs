use std::collections::BTreeSet;

use photorig_core::ImageId;

use super::{Order, State};

pub(crate) const MOST_SUMMARIZED_PHOTOS: usize = 500;

#[derive(Debug, Clone, Default)]
pub(crate) struct Selection {
    selected: BTreeSet<usize>,
    anchor: usize,
}

impl Selection {
    pub(crate) fn only(index: usize) -> Self {
        Self {
            selected: BTreeSet::from([index]),
            anchor: index,
        }
    }

    pub(crate) fn of_members_and_anchor(
        members: impl IntoIterator<Item = usize>,
        anchor: usize,
    ) -> Self {
        Self {
            selected: members.into_iter().collect(),
            anchor,
        }
    }

    pub(crate) fn anchor(&self) -> usize {
        self.anchor
    }

    pub(crate) fn contains(&self, index: usize) -> bool {
        self.selected.contains(&index)
    }

    pub(crate) fn members(&self) -> impl Iterator<Item = usize> + '_ {
        self.selected.iter().copied()
    }

    pub(crate) fn len(&self) -> usize {
        self.selected.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    pub(crate) fn has_same_members(&self, other: &Selection) -> bool {
        self.selected == other.selected
    }

    pub(crate) fn in_order(&self, order: &Order) -> Vec<usize> {
        let mut members: Vec<usize> = self
            .selected
            .iter()
            .copied()
            .filter(|&index| order.contains(index))
            .collect();
        members.sort_unstable_by_key(|&index| order.position_of(index));
        members
    }

    pub(crate) fn member_nearest(&self, index: usize, order: &Order) -> Option<usize> {
        if self.contains(index) {
            return Some(index);
        }
        let position = order.position_of(index).unwrap_or(0);
        self.selected
            .iter()
            .copied()
            .min_by_key(|&member| order.position_of(member).unwrap_or(0).abs_diff(position))
    }

    pub(crate) fn toggle(&mut self, index: usize) {
        if !self.selected.remove(&index) {
            self.selected.insert(index);
        }
        self.anchor = index;
    }

    pub(crate) fn extend_to(&mut self, index: usize, order: &Order) {
        let Some(target) = order.position_of(index) else {
            return;
        };
        let anchor = order.position_of(self.anchor).unwrap_or(target);
        let range = anchor.min(target)..=anchor.max(target);
        self.selected = order.visible()[range].iter().copied().collect();
    }

    pub(crate) fn select_each(&mut self, indices: impl IntoIterator<Item = usize>) {
        self.selected = indices.into_iter().collect();
    }

    pub(crate) fn clear(&mut self) {
        self.selected.clear();
    }

    pub(crate) fn retain_visible(&mut self, order: &Order) {
        self.selected.retain(|&index| order.contains(index));
    }
}

impl State {
    pub(crate) fn selected_indices(&self) -> Vec<usize> {
        self.action_targets()
    }

    pub(crate) fn has_several_selected(&self) -> bool {
        !self.is_compare() && self.selection.len() > 1
    }

    pub(crate) fn has_too_many_selected_to_summarize(&self) -> bool {
        self.has_several_selected() && self.selection.len() > MOST_SUMMARIZED_PHOTOS
    }

    pub(crate) fn selected_photos(&self) -> Vec<ImageId> {
        self.selected_indices()
            .into_iter()
            .filter_map(|index| self.photos.records.get(index))
            .map(|record| record.id)
            .collect()
    }

    pub(crate) fn select_several(&mut self, indices: Vec<usize>) {
        let mut selection = Selection::default();
        selection.select_each(
            indices
                .into_iter()
                .filter(|&index| index < self.photos.records.len()),
        );
        self.save_open_field_and_adopt(self.cursor, selection);
    }

    pub(crate) fn save_open_field_and_adopt(&mut self, cursor: usize, selection: Selection) {
        let cursor = self.cursor_belonging_to(&selection, cursor);
        if cursor == self.cursor && selection.has_same_members(&self.selection) {
            self.selection = selection;
            return;
        }
        self.commit_open_field();
        self.note_travel_to(cursor);
        self.cursor = cursor;
        self.selection = selection;
        self.show_selection_in_inspector();
        if self.is_single_view() {
            self.load_loupe_window();
        }
    }

    fn cursor_belonging_to(&self, selection: &Selection, cursor: usize) -> usize {
        if self.is_compare() {
            return cursor;
        }
        selection
            .member_nearest(cursor, &self.order)
            .unwrap_or(cursor)
    }

    fn note_travel_to(&mut self, cursor: usize) {
        if cursor != self.cursor {
            let from = self.order.position_of(self.cursor).unwrap_or(0);
            let to = self.order.position_of(cursor).unwrap_or(0);
            self.loupe.note_travel(from, to);
        }
    }

    fn show_selection_in_inspector(&mut self) {
        if self.has_several_selected() && !self.has_too_many_selected_to_summarize() {
            for index in self.selected_indices() {
                self.open_metadata(index);
            }
        }
        self.show_current_photo_in_inspector();
    }
}
