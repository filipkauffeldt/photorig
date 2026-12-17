use photorig_preview::FocusPoints;

use super::State;
use crate::focus_geometry::focus_center_in_picture;

impl State {
    pub(crate) fn focus_points_of(&self, index: usize) -> Option<&FocusPoints> {
        let photo = self.photos.records.get(index)?.id;
        let focus = &self.photos.shooting_info.get(&photo)?.focus;
        focus.is_known().then_some(focus)
    }

    pub(super) fn focus_center_in_picture_of(
        &self,
        index: usize,
        picture_width: f32,
        picture_height: f32,
    ) -> Option<(f32, f32)> {
        let area = self.focus_points_of(index)?.primary?;
        Some(focus_center_in_picture(
            area,
            self.orientation_of(index),
            picture_width,
            picture_height,
        ))
    }
}
