use rune::DragItem;

use super::{Photos, State};
use crate::drag_files::drag_item_carrying;

impl State {
    pub(crate) fn drag_out_from_thumbnail(&self, index: usize) -> Option<DragItem> {
        let photos = match self.browsing.selection().contains(index) {
            true => self.browsing.selection().in_order(self.browsing.order()),
            false => vec![index],
        };
        drag_item_of_photos(&self.photos, &photos)
    }

    pub(crate) fn drag_out_of_photo(&self, index: usize) -> Option<DragItem> {
        drag_item_of_photos(&self.photos, &[index])
    }
}

fn drag_item_of_photos(photos: &Photos, indices: &[usize]) -> Option<DragItem> {
    let records: Vec<_> = indices
        .iter()
        .filter(|&&index| !photos.placeholders().contains(index))
        .filter_map(|&index| photos.record(index))
        .collect();
    drag_item_carrying(&records)
}
