use rune::DragItem;

use super::State;
use crate::drag_files::drag_item_carrying;

impl State {
    pub(crate) fn drag_out_from_thumbnail(&self, index: usize) -> Option<DragItem> {
        let photos = match self.selection.contains(index) {
            true => self.selection.in_order(&self.order),
            false => vec![index],
        };
        self.drag_item_of_photos(&photos)
    }

    pub(crate) fn drag_out_of_photo(&self, index: usize) -> Option<DragItem> {
        self.drag_item_of_photos(&[index])
    }

    fn drag_item_of_photos(&self, photos: &[usize]) -> Option<DragItem> {
        let records: Vec<_> = photos
            .iter()
            .filter(|&&index| !self.photos.placeholders.contains(index))
            .filter_map(|&index| self.photos.records.get(index))
            .collect();
        drag_item_carrying(&records)
    }
}
