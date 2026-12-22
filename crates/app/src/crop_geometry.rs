use photorig_core::Orientation;
use photorig_meta::Crop;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CropRectangle {
    pub(crate) center_x: f32,
    pub(crate) center_y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) clockwise_degrees: f32,
}

pub(crate) fn crop_rectangle_in_picture(
    crop: Crop,
    orientation: Orientation,
    picture_width: f32,
    picture_height: f32,
) -> Option<CropRectangle> {
    let (sensor_width, sensor_height) = sensor_size(orientation, picture_width, picture_height);
    let on_sensor = crop_rectangle_on_sensor(crop, sensor_width, sensor_height)?;
    Some(turned_into_picture(
        on_sensor,
        (sensor_width, sensor_height),
        (picture_width, picture_height),
        orientation,
    ))
}

// The way back from the screen: the crop which `crop_rectangle_in_picture` shows as `rectangle`.
#[cfg_attr(not(test), expect(dead_code, reason = "the crop tool draws with it"))]
pub(crate) fn crop_from_rectangle_in_picture(
    rectangle: CropRectangle,
    orientation: Orientation,
    picture_width: f32,
    picture_height: f32,
) -> Crop {
    let (sensor_width, sensor_height) = sensor_size(orientation, picture_width, picture_height);
    let on_sensor = turned_onto_sensor(
        rectangle,
        (picture_width, picture_height),
        (sensor_width, sensor_height),
        orientation,
    );
    crop_of_rectangle_on_sensor(on_sensor, sensor_width, sensor_height)
}

pub(crate) fn sensor_size(
    orientation: Orientation,
    picture_width: f32,
    picture_height: f32,
) -> (f32, f32) {
    match orientation.swaps_dimensions() {
        true => (picture_height, picture_width),
        false => (picture_width, picture_height),
    }
}

fn crop_rectangle_on_sensor(
    crop: Crop,
    sensor_width: f32,
    sensor_height: f32,
) -> Option<CropRectangle> {
    let (left, right) = (
        crop.left.clamp(0.0, 1.0) * sensor_width,
        crop.right.clamp(0.0, 1.0) * sensor_width,
    );
    let (top, bottom) = (
        crop.top.clamp(0.0, 1.0) * sensor_height,
        crop.bottom.clamp(0.0, 1.0) * sensor_height,
    );
    let (half_width, half_height) = unrotated(
        (right - left) / 2.0,
        (bottom - top) / 2.0,
        crop.angle_degrees,
    );
    let rectangle = CropRectangle {
        center_x: (left + right) / 2.0,
        center_y: (top + bottom) / 2.0,
        width: half_width * 2.0,
        height: half_height * 2.0,
        clockwise_degrees: crop.angle_degrees,
    };
    (rectangle.width > 0.0 && rectangle.height > 0.0).then_some(rectangle)
}

fn crop_of_rectangle_on_sensor(
    rectangle: CropRectangle,
    sensor_width: f32,
    sensor_height: f32,
) -> Crop {
    let (half_width, half_height) = rotated(
        rectangle.width / 2.0,
        rectangle.height / 2.0,
        rectangle.clockwise_degrees,
    );
    Crop {
        left: (rectangle.center_x - half_width) / sensor_width,
        top: (rectangle.center_y - half_height) / sensor_height,
        right: (rectangle.center_x + half_width) / sensor_width,
        bottom: (rectangle.center_y + half_height) / sensor_height,
        angle_degrees: rectangle.clockwise_degrees,
    }
}

fn rotated(x: f32, y: f32, clockwise_degrees: f32) -> (f32, f32) {
    let (sin, cos) = clockwise_degrees.to_radians().sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

fn unrotated(x: f32, y: f32, clockwise_degrees: f32) -> (f32, f32) {
    let (sin, cos) = clockwise_degrees.to_radians().sin_cos();
    (x * cos + y * sin, -x * sin + y * cos)
}

fn turned_into_picture(
    on_sensor: CropRectangle,
    (sensor_width, sensor_height): (f32, f32),
    (picture_width, picture_height): (f32, f32),
    orientation: Orientation,
) -> CropRectangle {
    let (center_x, center_y) = sensor_point_in_picture(
        (
            on_sensor.center_x / sensor_width,
            on_sensor.center_y / sensor_height,
        ),
        orientation,
    );
    let (width, height) = match orientation.swaps_dimensions() {
        true => (on_sensor.height, on_sensor.width),
        false => (on_sensor.width, on_sensor.height),
    };
    let clockwise_degrees = match is_mirrored(orientation) {
        true => -on_sensor.clockwise_degrees,
        false => on_sensor.clockwise_degrees,
    };
    CropRectangle {
        center_x: center_x * picture_width,
        center_y: center_y * picture_height,
        width,
        height,
        clockwise_degrees,
    }
}

fn turned_onto_sensor(
    in_picture: CropRectangle,
    (picture_width, picture_height): (f32, f32),
    (sensor_width, sensor_height): (f32, f32),
    orientation: Orientation,
) -> CropRectangle {
    let (center_x, center_y) = picture_point_on_sensor(
        (
            in_picture.center_x / picture_width,
            in_picture.center_y / picture_height,
        ),
        orientation,
    );
    let (width, height) = match orientation.swaps_dimensions() {
        true => (in_picture.height, in_picture.width),
        false => (in_picture.width, in_picture.height),
    };
    let clockwise_degrees = match is_mirrored(orientation) {
        true => -in_picture.clockwise_degrees,
        false => in_picture.clockwise_degrees,
    };
    CropRectangle {
        center_x: center_x * sensor_width,
        center_y: center_y * sensor_height,
        width,
        height,
        clockwise_degrees,
    }
}

fn picture_point_on_sensor(point: (f32, f32), orientation: Orientation) -> (f32, f32) {
    // Every other orientation undoes itself.
    let undoing = match orientation {
        Orientation::Rotate90 => Orientation::Rotate270,
        Orientation::Rotate270 => Orientation::Rotate90,
        own_inverse => own_inverse,
    };
    sensor_point_in_picture(point, undoing)
}

pub(crate) fn sensor_point_in_picture((x, y): (f32, f32), orientation: Orientation) -> (f32, f32) {
    match orientation {
        Orientation::Normal => (x, y),
        Orientation::FlipH => (1.0 - x, y),
        Orientation::Rotate180 => (1.0 - x, 1.0 - y),
        Orientation::FlipV => (x, 1.0 - y),
        Orientation::Transpose => (y, x),
        Orientation::Rotate90 => (1.0 - y, x),
        Orientation::Transverse => (1.0 - y, 1.0 - x),
        Orientation::Rotate270 => (y, 1.0 - x),
    }
}

fn is_mirrored(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::FlipH | Orientation::FlipV | Orientation::Transpose | Orientation::Transverse
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f32 = 0.01;

    fn crop_on_sensor(
        (center_x, center_y): (f32, f32),
        (width, height): (f32, f32),
        clockwise_degrees: f32,
        (sensor_width, sensor_height): (f32, f32),
    ) -> Crop {
        let rectangle = CropRectangle {
            center_x,
            center_y,
            width,
            height,
            clockwise_degrees,
        };
        crop_of_rectangle_on_sensor(rectangle, sensor_width, sensor_height)
    }

    fn straight_crop(left: f32, top: f32, right: f32, bottom: f32) -> Crop {
        Crop {
            left,
            top,
            right,
            bottom,
            angle_degrees: 0.0,
        }
    }

    fn assert_rectangle(actual: CropRectangle, expected: [f32; 5]) {
        let actual = [
            actual.center_x,
            actual.center_y,
            actual.width,
            actual.height,
            actual.clockwise_degrees,
        ];
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < TOLERANCE,
                "{actual:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn a_landscape_crop_maps_to_its_pixels_in_the_picture() {
        let crop = straight_crop(0.25, 0.25, 0.75, 0.75);

        let rectangle = crop_rectangle_in_picture(crop, Orientation::Normal, 400.0, 200.0).unwrap();

        assert_rectangle(rectangle, [200.0, 100.0, 200.0, 100.0, 0.0]);
    }

    #[test]
    fn a_crop_off_centre_keeps_its_offset() {
        let crop = straight_crop(0.1, 0.2, 0.5, 0.6);

        let rectangle = crop_rectangle_in_picture(crop, Orientation::Normal, 400.0, 200.0).unwrap();

        assert_rectangle(rectangle, [120.0, 80.0, 160.0, 80.0, 0.0]);
    }

    #[test]
    fn a_portrait_taken_with_orientation_six_turns_the_crop_clockwise() {
        let crop = straight_crop(0.1, 0.2, 0.5, 0.6);

        let rectangle =
            crop_rectangle_in_picture(crop, Orientation::Rotate90, 200.0, 300.0).unwrap();

        assert_rectangle(rectangle, [120.0, 90.0, 80.0, 120.0, 0.0]);
    }

    #[test]
    fn a_portrait_taken_with_orientation_eight_turns_the_crop_counter_clockwise() {
        let crop = straight_crop(0.1, 0.2, 0.5, 0.6);

        let rectangle =
            crop_rectangle_in_picture(crop, Orientation::Rotate270, 200.0, 300.0).unwrap();

        assert_rectangle(rectangle, [80.0, 210.0, 80.0, 120.0, 0.0]);
    }

    #[test]
    fn a_crop_in_an_upside_down_photo_lands_on_the_opposite_side() {
        let crop = straight_crop(0.0, 0.0, 0.5, 0.5);

        let rectangle =
            crop_rectangle_in_picture(crop, Orientation::Rotate180, 400.0, 200.0).unwrap();

        assert_rectangle(rectangle, [300.0, 150.0, 200.0, 100.0, 0.0]);
    }

    #[test]
    fn a_straightened_crop_recovers_its_size_and_angle() {
        let sensor = (400.0, 200.0);
        let crop = crop_on_sensor((200.0, 100.0), (240.0, 120.0), 10.0, sensor);

        let rectangle =
            crop_rectangle_in_picture(crop, Orientation::Normal, sensor.0, sensor.1).unwrap();

        assert_rectangle(rectangle, [200.0, 100.0, 240.0, 120.0, 10.0]);
    }

    #[test]
    fn a_straightened_crop_in_a_portrait_keeps_its_angle_and_swaps_its_sides() {
        let sensor = (300.0, 200.0);
        let crop = crop_on_sensor((150.0, 100.0), (180.0, 90.0), -4.0, sensor);

        let rectangle =
            crop_rectangle_in_picture(crop, Orientation::Rotate90, sensor.1, sensor.0).unwrap();

        assert_rectangle(rectangle, [100.0, 150.0, 90.0, 180.0, -4.0]);
    }

    #[test]
    fn a_mirrored_photo_reverses_the_straightening_angle() {
        let sensor = (400.0, 200.0);
        let crop = crop_on_sensor((200.0, 100.0), (240.0, 120.0), 10.0, sensor);

        let rectangle =
            crop_rectangle_in_picture(crop, Orientation::FlipH, sensor.0, sensor.1).unwrap();

        assert_rectangle(rectangle, [200.0, 100.0, 240.0, 120.0, -10.0]);
    }

    #[test]
    fn a_crop_reaching_far_outside_the_picture_is_limited_to_the_picture() {
        let crop = Crop {
            left: -1e30,
            top: -1e30,
            right: 1e30,
            bottom: 1e30,
            angle_degrees: 1.0,
        };

        let rectangle = crop_rectangle_in_picture(crop, Orientation::Normal, 400.0, 200.0).unwrap();

        assert_rectangle(rectangle, [200.0, 100.0, 403.43, 192.989, 1.0]);
    }

    #[test]
    fn a_crop_with_no_area_gives_no_rectangle() {
        let crop = straight_crop(0.5, 0.2, 0.5, 0.6);

        assert_eq!(
            crop_rectangle_in_picture(crop, Orientation::Normal, 400.0, 200.0),
            None
        );
    }

    const EVERY_ORIENTATION: [Orientation; 8] = [
        Orientation::Normal,
        Orientation::FlipH,
        Orientation::Rotate180,
        Orientation::FlipV,
        Orientation::Transpose,
        Orientation::Rotate90,
        Orientation::Transverse,
        Orientation::Rotate270,
    ];

    #[test]
    fn a_crop_goes_to_the_screen_and_back_in_every_orientation_and_at_any_angle() {
        let sensor = (600.0, 400.0);
        for orientation in EVERY_ORIENTATION {
            let (picture_width, picture_height) = sensor_size(orientation, sensor.0, sensor.1);
            for angle in [-45.0, -14.7646, -1.0, 0.0, 0.5, 7.0, 45.0] {
                // Taller than wide, so the steep angles put the left corner right of the right one.
                let crop = crop_on_sensor((230.0, 190.0), (90.0, 180.0), angle, sensor);

                let rectangle =
                    crop_rectangle_in_picture(crop, orientation, picture_width, picture_height)
                        .unwrap();
                let back = crop_from_rectangle_in_picture(
                    rectangle,
                    orientation,
                    picture_width,
                    picture_height,
                );

                let pairs = [
                    (back.left, crop.left),
                    (back.top, crop.top),
                    (back.right, crop.right),
                    (back.bottom, crop.bottom),
                    (back.angle_degrees, crop.angle_degrees),
                ];
                for (back, original) in pairs {
                    assert!(
                        (back - original).abs() < 0.0001,
                        "{orientation:?} at {angle}: {back} != {original}"
                    );
                }
            }
        }
    }

    // The numbers Lightroom Classic 8.0 wrote for a straightened 4 x 5 crop of a 3:2 picture.
    #[test]
    fn a_straightened_crop_lightroom_wrote_has_the_shape_chosen_there() {
        let crop = Crop {
            left: 0.372586,
            top: 0.268112,
            right: 0.835012,
            bottom: 0.782795,
            angle_degrees: -14.7646,
        };

        let rectangle =
            crop_rectangle_in_picture(crop, Orientation::Normal, 6000.0, 4000.0).unwrap();

        assert!((rectangle.width / rectangle.height - 0.8).abs() < 0.0001);
    }
}
