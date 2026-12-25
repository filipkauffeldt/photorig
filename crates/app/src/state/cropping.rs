use std::collections::HashMap;

use photorig_meta::{Crop, CropStatement};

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
        let stated_of: HashMap<usize, CropStatement> = (crops.iter())
            .map(|&(index, crop)| (index, CropStatement::of(crop.and_then(Crop::as_written))))
            .collect();
        let step = self.save_marks_of(&indices, |index, _| MarkEdit::Crop(stated_of[&index]));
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
    fn a_stated_no_crop_holds_whether_the_header_or_the_sidecar_is_read_first() {
        let mut state = five_column_state(3);
        let says_none = |photo| ScannedPhoto {
            photo,
            marks: Marks::default(),
            fields: MetadataFields::default(),
            crop: CropStatement::NoCrop,
        };

        state.photos.adopt_camera_crop(ImageId(0), Some(a_crop()));
        state.show_scanned_photo(says_none(ImageId(0)));
        state.show_scanned_photo(says_none(ImageId(1)));
        state.photos.adopt_camera_crop(ImageId(1), Some(a_crop()));
        state.photos.adopt_camera_crop(ImageId(2), Some(a_crop()));

        assert_eq!(state.photos.crop_of(0), None);
        assert_eq!(state.photos.crop_of(1), None);
        assert_eq!(state.photos.crop_of(2), Some(a_crop()));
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
            crop: CropStatement::Cropped(a_crop()),
        });

        assert_eq!(state.photos.crop_of(1), None);
    }
}
