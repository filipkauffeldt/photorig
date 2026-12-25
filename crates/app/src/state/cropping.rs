use std::collections::HashMap;

use photorig_meta::Crop;

use super::State;
use crate::metadata::{MarkEdit, StepId};

impl State {
    pub(crate) fn crop_photo(&mut self, index: usize, crop: Option<Crop>) {
        if self.open_metadata(index).is_some() {
            self.crop_photos(&[(index, crop)]);
        }
    }

    // The photos are open; all of them are one undo step.
    pub(super) fn crop_photos(&mut self, crops: &[(usize, Option<Crop>)]) -> Option<StepId> {
        let indices: Vec<usize> = crops.iter().map(|&(index, _)| index).collect();
        let crop_of: HashMap<usize, Option<Crop>> = (crops.iter())
            .map(|&(index, crop)| (index, crop.and_then(Crop::as_written)))
            .collect();
        let step = self.save_marks_of(&indices, |index, _| MarkEdit::Crop(crop_of[&index]));
        for index in indices {
            let Some(photo) = self.photos.record(index).map(|record| record.id) else {
                continue;
            };
            if let Some(held) = self.metadata.crop(photo) {
                self.photos.adopt_crop(photo, held);
            }
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::{Action, ImageId, MetadataFields};
    use rune::Tx;

    use super::*;
    use crate::metadata::{Marks, ScannedPhoto};
    use crate::state::tests::five_column_state;

    fn a_crop() -> Crop {
        Crop {
            left: 0.1,
            top: 0.2,
            right: 0.9,
            bottom: 0.8,
            angle_degrees: 0.0,
        }
    }

    #[test]
    fn the_screen_follows_a_crop_and_its_undo_and_redo() {
        let mut state = five_column_state(3);

        state.crop_photo(1, Some(a_crop()));
        assert_eq!(state.photos.crop_of(1), Some(a_crop()));
        state.apply(Action::Undo, &mut Tx::default());
        assert_eq!(state.photos.crop_of(1), None);
        state.apply(Action::Redo, &mut Tx::default());

        assert_eq!(state.photos.crop_of(1), Some(a_crop()));
    }

    #[test]
    fn a_sidecar_scan_arriving_late_does_not_bring_back_a_removed_crop() {
        let mut state = five_column_state(3);
        state.crop_photo(1, Some(a_crop()));
        state.crop_photo(1, None);

        state.show_scanned_photo(ScannedPhoto {
            photo: ImageId(1),
            marks: Marks::default(),
            fields: MetadataFields::default(),
            crop: Some(a_crop()),
        });

        assert_eq!(state.photos.crop_of(1), None);
    }
}
