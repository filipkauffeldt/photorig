use cull_core::ImageId;

use super::State;

impl State {
    pub(crate) fn selected_indices(&self) -> Vec<usize> {
        match self.selection.is_empty() {
            false => self.selection.clone(),
            true if self.records.is_empty() => Vec::new(),
            true => vec![self.cursor],
        }
    }

    pub(crate) fn has_several_selected(&self) -> bool {
        self.selection.len() > 1
    }

    pub(crate) fn selected_photos(&self) -> Vec<ImageId> {
        self.selected_indices()
            .into_iter()
            .filter_map(|index| self.records.get(index))
            .map(|record| record.id)
            .collect()
    }

    pub(crate) fn select_several(&mut self, mut indices: Vec<usize>) {
        self.commit_open_field();
        indices.retain(|&index| index < self.records.len());
        indices.sort_unstable();
        indices.dedup();
        for &index in &indices {
            self.open_metadata(index);
        }
        self.selection = indices;
    }
}
