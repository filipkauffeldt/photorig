use rune::{El, el};

use super::marks::cover;
use super::picture::{decoded_shown_aspect, fitted_size};
use crate::crop_geometry::crop_rectangle_in_picture;
use crate::state::State;
use crate::theme::{colors, size};

pub(super) fn crop_outline(
    state: &State,
    index: usize,
    frame_width: f32,
    frame_height: f32,
    key: String,
) -> Option<El> {
    if !state.settings.general.show_crop {
        return None;
    }
    let crop = *state
        .photos
        .crops
        .get(&state.photos.records.get(index)?.id)?;
    let aspect = decoded_shown_aspect(state, index)?;
    let (picture_width, picture_height) = fitted_size(aspect, frame_width, frame_height);
    let rectangle = crop_rectangle_in_picture(
        crop,
        state.photos.orientation_of(index),
        picture_width,
        picture_height,
    )?;
    let picture_left = (frame_width - picture_width) / 2.0;
    let picture_top = (frame_height - picture_height) / 2.0;
    let outline = el()
        .key(key)
        .absolute(
            picture_left + rectangle.center_x - rectangle.width / 2.0,
            picture_top + rectangle.center_y - rectangle.height / 2.0,
        )
        .size(rectangle.width, rectangle.height)
        .border(size::CROP_LINE, colors().crop_line)
        .rotate(rectangle.clockwise_degrees.to_radians());
    Some(cover().child(outline))
}
