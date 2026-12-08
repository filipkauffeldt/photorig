use photorig_core::Orientation;
use photorig_preview::FocusArea;

use crate::crop_geometry::{sensor_point_in_picture, sensor_size};

const FRAME_SMALLEST_SIDE: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FocusRectangle {
    pub(crate) center_x: f32,
    pub(crate) center_y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

pub(crate) fn focus_rectangle_in_picture(
    area: FocusArea,
    orientation: Orientation,
    picture_width: f32,
    picture_height: f32,
) -> FocusRectangle {
    let (center_x, center_y) =
        focus_center_in_picture(area, orientation, picture_width, picture_height);
    let (sensor_width, sensor_height) = sensor_size(orientation, picture_width, picture_height);
    let (width, height) = (area.width * sensor_width, area.height * sensor_height);
    let (width, height) = match orientation.swaps_dimensions() {
        true => (height, width),
        false => (width, height),
    };
    FocusRectangle {
        center_x,
        center_y,
        width: width.max(FRAME_SMALLEST_SIDE),
        height: height.max(FRAME_SMALLEST_SIDE),
    }
}

pub(crate) fn focus_center_in_picture(
    area: FocusArea,
    orientation: Orientation,
    picture_width: f32,
    picture_height: f32,
) -> (f32, f32) {
    let (x, y) = sensor_point_in_picture((area.center_x, area.center_y), orientation);
    (x * picture_width, y * picture_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f32 = 0.01;

    fn left_third_upper_area() -> FocusArea {
        FocusArea {
            center_x: 0.25,
            center_y: 0.4,
            width: 0.1,
            height: 0.2,
        }
    }

    fn assert_rectangle(actual: FocusRectangle, expected: [f32; 4]) {
        let actual = [
            actual.center_x,
            actual.center_y,
            actual.width,
            actual.height,
        ];
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < TOLERANCE,
                "{actual} vs {expected}"
            );
        }
    }

    #[test]
    fn a_landscape_photo_places_the_area_by_its_fractions() {
        let rectangle =
            focus_rectangle_in_picture(left_third_upper_area(), Orientation::Normal, 600.0, 400.0);

        assert_rectangle(rectangle, [150.0, 160.0, 60.0, 80.0]);
    }

    #[test]
    fn a_portrait_taken_with_orientation_six_turns_the_area_clockwise() {
        let rectangle = focus_rectangle_in_picture(
            left_third_upper_area(),
            Orientation::Rotate90,
            400.0,
            600.0,
        );

        assert_rectangle(rectangle, [240.0, 150.0, 80.0, 60.0]);
    }

    #[test]
    fn a_portrait_taken_with_orientation_eight_turns_the_area_counter_clockwise() {
        let rectangle = focus_rectangle_in_picture(
            left_third_upper_area(),
            Orientation::Rotate270,
            400.0,
            600.0,
        );

        assert_rectangle(rectangle, [160.0, 450.0, 80.0, 60.0]);
    }

    #[test]
    fn an_upside_down_photo_puts_the_area_on_the_opposite_side() {
        let rectangle = focus_rectangle_in_picture(
            left_third_upper_area(),
            Orientation::Rotate180,
            600.0,
            400.0,
        );

        assert_rectangle(rectangle, [450.0, 240.0, 60.0, 80.0]);
    }

    #[test]
    fn a_tiny_area_still_gets_a_visible_frame() {
        let tiny = FocusArea {
            center_x: 0.5,
            center_y: 0.5,
            width: 0.001,
            height: 0.001,
        };

        let rectangle = focus_rectangle_in_picture(tiny, Orientation::Normal, 600.0, 400.0);

        assert_eq!(
            (rectangle.width, rectangle.height),
            (FRAME_SMALLEST_SIDE, FRAME_SMALLEST_SIDE)
        );
    }

    #[test]
    fn the_centre_of_the_frame_is_the_centre_whatever_the_orientation() {
        let middle = FocusArea {
            center_x: 0.5,
            center_y: 0.5,
            width: 0.05,
            height: 0.05,
        };

        let (x, y) = focus_center_in_picture(middle, Orientation::Transverse, 400.0, 600.0);

        assert!((x - 200.0).abs() < TOLERANCE && (y - 300.0).abs() < TOLERANCE);
    }
}
