use photorig_preview::FocusArea;
use rune::{El, el};

use super::marks::cover;
use super::picture::{PictureSources, decoded_shown_aspect, fitted_size};
use crate::focus_geometry::focus_rectangle_in_picture;
use crate::state::State;
use crate::theme::{colors, size};

pub(super) fn focus_frames(
    state: &State,
    index: usize,
    frame_width: f32,
    frame_height: f32,
) -> Option<El> {
    if !state.settings.general.show_focus_point {
        return None;
    }
    let focus = state.photos.focus_points_of(index)?;
    let aspect = decoded_shown_aspect(PictureSources::of(state), index)?;
    let (picture_width, picture_height) = fitted_size(aspect, frame_width, frame_height);
    let picture_left = (frame_width - picture_width) / 2.0;
    let picture_top = (frame_height - picture_height) / 2.0;
    let orientation = state.photos.orientation_of(index);
    let frame = |area: FocusArea, key: String, color| {
        let rectangle =
            focus_rectangle_in_picture(area, orientation, picture_width, picture_height);
        el().key(key)
            .absolute(
                picture_left + rectangle.center_x - rectangle.width / 2.0,
                picture_top + rectangle.center_y - rectangle.height / 2.0,
            )
            .size(rectangle.width, rectangle.height)
            .border(size::FOCUS_LINE, color)
    };
    let others = focus.others.iter().enumerate().map(|(number, &area)| {
        frame(
            area,
            format!("focus-other{number}"),
            colors().focus_line_faint,
        )
    });
    let primary = focus
        .primary
        .map(|area| frame(area, "focus-point".to_owned(), colors().focus_line));
    Some(cover().children(others.chain(primary)))
}
