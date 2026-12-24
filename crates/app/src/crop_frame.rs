use photorig_core::Orientation;
use photorig_meta::Crop;

use crate::crop_geometry::{
    CropRectangle, crop_from_rectangle_in_picture, crop_rectangle_in_picture, rotated,
};

pub(crate) const MOST_STRAIGHTENING_DEGREES: f32 = 45.0;

const SMALLEST_EDGE_PIXELS: f32 = 16.0;
// Float rounding leaves a frame that touches an edge this far to either side of it.
const EDGE_SLACK_PIXELS: f32 = 0.01;
const WHOLE_PICTURE_WITHIN_PIXELS: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Picture {
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    pub(crate) center_from_middle: [f32; 2],
    pub(crate) half: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Side {
    pub(crate) across: i8,
    pub(crate) down: i8,
}

impl Picture {
    fn half(self) -> [f32; 2] {
        [self.width / 2.0, self.height / 2.0]
    }
}

impl Frame {
    pub(crate) fn whole(picture: Picture) -> Self {
        Self {
            center_from_middle: [0.0, 0.0],
            half: picture.half(),
        }
    }

    pub(crate) fn ratio(self) -> f32 {
        self.half[0] / self.half[1]
    }

    fn corner(self, [across, down]: [f32; 2], turn: f32) -> [f32; 2] {
        let (x, y) = rotated(across * self.half[0], down * self.half[1], -turn);
        [
            self.center_from_middle[0] + x,
            self.center_from_middle[1] + y,
        ]
    }

    fn reach(self, turn: f32) -> [f32; 2] {
        let (sin, cos) = turn.to_radians().sin_cos();
        let (sin, cos) = (sin.abs(), cos.abs());
        let [width, height] = self.half;
        [width * cos + height * sin, width * sin + height * cos]
    }
}

pub(crate) fn fitted(frame: Frame, picture: Picture, turn: f32) -> Frame {
    let limit = picture.half();
    let center_from_middle =
        [0, 1].map(|axis| frame.center_from_middle[axis].clamp(-limit[axis], limit[axis]));
    let reach = frame.reach(turn);
    let scale = [0, 1]
        .map(|axis| (limit[axis] - center_from_middle[axis].abs()) / reach[axis])
        .into_iter()
        .fold(1.0, f32::min)
        .max(0.0);
    Frame {
        center_from_middle,
        half: frame.half.map(|half| half * scale),
    }
}

pub(crate) fn moved(frame: Frame, picture: Picture, turn: f32, [right, down]: [f32; 2]) -> Frame {
    let (x, y) = rotated(right, down, -turn);
    let (limit, reach) = (picture.half(), frame.reach(turn));
    let center_from_middle = [(0, x), (1, y)].map(|(axis, step)| {
        let room = (limit[axis] - reach[axis]).max(0.0);
        (frame.center_from_middle[axis] + step).clamp(-room, room)
    });
    Frame {
        center_from_middle,
        ..frame
    }
}

pub(crate) fn resized(
    frame: Frame,
    side: Side,
    [right, down]: [f32; 2],
    ratio: Option<f32>,
    picture: Picture,
    turn: f32,
) -> Frame {
    let dragged_width = 2.0 * frame.half[0] + f32::from(side.across) * right;
    let dragged_height = 2.0 * frame.half[1] + f32::from(side.down) * down;
    match ratio {
        Some(ratio) => {
            let (ratio, width) = match (side.across, side.down) {
                (0, _) => (ratio, dragged_height * ratio),
                (_, 0) => (ratio, dragged_width),
                _ => {
                    let ratio = standing_as_dragged(ratio, [dragged_width, dragged_height]);
                    (ratio, dragged_width.max(dragged_height * ratio))
                }
            };
            let width = width.max(SMALLEST_EDGE_PIXELS * ratio.max(1.0));
            let target = anchored(frame, side, [width, width / ratio], turn);
            let start = largest_of_ratio_within(frame, side, ratio, turn);
            furthest_towards(start, target, picture, turn)
        }
        None => {
            let across = Side { down: 0, ..side };
            let width = dragged_width.max(SMALLEST_EDGE_PIXELS);
            let target = anchored(frame, across, [width, 2.0 * frame.half[1]], turn);
            let widened = furthest_towards(frame, target, picture, turn);
            let upright = Side { across: 0, ..side };
            let height = dragged_height.max(SMALLEST_EDGE_PIXELS);
            let target = anchored(widened, upright, [2.0 * widened.half[0], height], turn);
            furthest_towards(widened, target, picture, turn)
        }
    }
}

pub(crate) fn drawn(
    anchor: [f32; 2],
    pointer: [f32; 2],
    ratio: Option<f32>,
    picture: Picture,
) -> Frame {
    let limit = picture.half();
    let anchor = [0, 1].map(|axis| anchor[axis].clamp(-limit[axis], limit[axis]));
    let toward = [0, 1].map(|axis| 1.0_f32.copysign(pointer[axis] - anchor[axis]));
    let reach = [0, 1].map(|axis| (pointer[axis] - anchor[axis]).abs());
    let room = [0, 1].map(|axis| limit[axis] - toward[axis] * anchor[axis]);
    let size = match ratio {
        None => [0, 1].map(|axis| reach[axis].min(room[axis]).max(SMALLEST_EDGE_PIXELS)),
        Some(ratio) => {
            let ratio = standing_as_dragged(ratio, reach);
            let width = reach[0]
                .max(reach[1] * ratio)
                .min(room[0])
                .min(room[1] * ratio)
                .max(SMALLEST_EDGE_PIXELS * ratio.max(1.0));
            [width, width / ratio]
        }
    };
    let frame = Frame {
        center_from_middle: [0, 1].map(|axis| anchor[axis] + toward[axis] * size[axis] / 2.0),
        half: size.map(|length| length / 2.0),
    };
    moved(frame, picture, 0.0, [0.0, 0.0])
}

fn largest_of_ratio_within(frame: Frame, side: Side, ratio: f32, turn: f32) -> Frame {
    let width = (2.0 * frame.half[0]).min(2.0 * frame.half[1] * ratio);
    anchored(frame, side, [width, width / ratio], turn)
}

fn standing_as_dragged(ratio: f32, [width, height]: [f32; 2]) -> f32 {
    match width.max(0.0) >= height.max(0.0) {
        true => ratio.max(ratio.recip()),
        false => ratio.min(ratio.recip()),
    }
}

fn anchored(frame: Frame, side: Side, [width, height]: [f32; 2], turn: f32) -> Frame {
    let right = f32::from(side.across) * (width / 2.0 - frame.half[0]);
    let down = f32::from(side.down) * (height / 2.0 - frame.half[1]);
    let (x, y) = rotated(right, down, -turn);
    Frame {
        center_from_middle: [
            frame.center_from_middle[0] + x,
            frame.center_from_middle[1] + y,
        ],
        half: [width / 2.0, height / 2.0],
    }
}

// Frames inside the picture form a convex set: no step short of the first edge met leaves it.
fn furthest_towards(start: Frame, target: Frame, picture: Picture, turn: f32) -> Frame {
    let mut share = 1.0_f32;
    for signs in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
        let (from, to) = (start.corner(signs, turn), target.corner(signs, turn));
        for (axis, limit) in picture.half().into_iter().enumerate() {
            if to[axis].abs() <= limit + EDGE_SLACK_PIXELS {
                continue;
            }
            let edge = limit.copysign(to[axis]);
            let allowed = (edge - from[axis]) / (to[axis] - from[axis]);
            share = share.min(allowed.clamp(0.0, 1.0));
        }
    }
    let between = |from: f32, to: f32| from + (to - from) * share;
    Frame {
        center_from_middle: [0, 1].map(|axis| {
            between(
                start.center_from_middle[axis],
                target.center_from_middle[axis],
            )
        }),
        half: [0, 1].map(|axis| between(start.half[axis], target.half[axis])),
    }
}

pub(crate) fn shaped(region: Frame, ratio: f32) -> Frame {
    let [width, height] = region.half;
    let half = match width / height > ratio {
        true => [height * ratio, height],
        false => [width, width / ratio],
    };
    Frame { half, ..region }
}

pub(crate) fn frame_of(
    crop: Crop,
    orientation: Orientation,
    picture: Picture,
) -> Option<(Frame, f32)> {
    let rectangle = crop_rectangle_in_picture(crop, orientation, picture.width, picture.height)?;
    let [half_width, half_height] = picture.half();
    let frame = Frame {
        center_from_middle: [
            rectangle.center_x - half_width,
            rectangle.center_y - half_height,
        ],
        half: [rectangle.width / 2.0, rectangle.height / 2.0],
    };
    let turn = (0.0 - rectangle.clockwise_degrees)
        .clamp(-MOST_STRAIGHTENING_DEGREES, MOST_STRAIGHTENING_DEGREES);
    Some((frame, turn))
}

pub(crate) fn is_whole(frame: Frame, picture: Picture) -> bool {
    let is_near = |one: f32, other: f32| (one - other).abs() < WHOLE_PICTURE_WITHIN_PIXELS;
    let [half_width, half_height] = picture.half();
    is_near(frame.half[0], half_width) && is_near(frame.half[1], half_height)
}

pub(crate) fn crop_of(
    frame: Frame,
    turn: f32,
    orientation: Orientation,
    picture: Picture,
) -> Option<Crop> {
    if turn == 0.0 && is_whole(frame, picture) {
        return None;
    }
    let [half_width, half_height] = picture.half();
    let rectangle = CropRectangle {
        center_x: frame.center_from_middle[0] + half_width,
        center_y: frame.center_from_middle[1] + half_height,
        width: frame.half[0] * 2.0,
        height: frame.half[1] * 2.0,
        clockwise_degrees: 0.0 - turn,
    };
    crop_from_rectangle_in_picture(rectangle, orientation, picture.width, picture.height)
        .as_written()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crop_geometry::sensor_size;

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
    const ANGLES: [f32; 9] = [-45.0, -14.7646, -3.0, -0.1, 0.0, 0.1, 7.0, 30.0, 45.0];
    const LANDSCAPE: Picture = Picture {
        width: 6000.0,
        height: 4000.0,
    };

    fn frame(center_from_middle: [f32; 2], half: [f32; 2]) -> Frame {
        Frame {
            center_from_middle,
            half,
        }
    }

    fn assert_inside(frame: Frame, picture: Picture, turn: f32) {
        for signs in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
            let [x, y] = frame.corner(signs, turn);
            let [half_width, half_height] = picture.half();
            assert!(
                x.abs() <= half_width + 0.1 && y.abs() <= half_height + 0.1,
                "{frame:?} turned {turn} reaches {x}, {y}"
            );
        }
    }

    fn assert_near(actual: Frame, expected: Frame) {
        let values = |frame: Frame| [frame.center_from_middle, frame.half].concat();
        for (actual_value, expected_value) in values(actual).into_iter().zip(values(expected)) {
            assert!(
                (actual_value - expected_value).abs() < 0.1,
                "{actual:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn a_crop_never_shows_an_empty_corner_in_any_orientation_at_any_angle() {
        let shapes = [1.5, 2.0 / 3.0, 1.0, 16.0 / 9.0, 4.0];
        for orientation in EVERY_ORIENTATION {
            let (width, height) = sensor_size(orientation, 6000.0, 4000.0);
            let picture = Picture { width, height };
            for turn in ANGLES {
                for ratio in shapes {
                    let shown = fitted(shaped(Frame::whole(picture), ratio), picture, turn);
                    let Some(crop) = crop_of(shown, turn, orientation, picture) else {
                        continue;
                    };
                    let (reopened, reopened_turn) = frame_of(crop, orientation, picture).unwrap();

                    assert!((reopened_turn - turn).abs() < 0.001);
                    assert_near(reopened, shown);
                    assert_inside(reopened, picture, reopened_turn);
                }
            }
        }
    }

    #[test]
    fn turning_shrinks_the_frame_about_its_centre_and_turning_back_restores_it() {
        let set_by_the_user = frame([600.0, -200.0], [2000.0, 1500.0]);

        let turned = fitted(set_by_the_user, LANDSCAPE, 20.0);

        assert_eq!(
            turned.center_from_middle,
            set_by_the_user.center_from_middle
        );
        assert!(turned.half[1] < 1500.0);
        assert!((turned.ratio() - set_by_the_user.ratio()).abs() < 0.0001);
        assert_inside(turned, LANDSCAPE, 20.0);
        assert_eq!(fitted(set_by_the_user, LANDSCAPE, 0.0), set_by_the_user);
    }

    #[test]
    fn a_moved_frame_slides_along_the_edge_it_meets() {
        let start = frame([0.0, 0.0], [1000.0, 1000.0]);

        let slid = moved(start, LANDSCAPE, 0.0, [500.0, 5000.0]);

        assert_near(slid, frame([500.0, 1000.0], [1000.0, 1000.0]));
    }

    #[test]
    fn a_moved_frame_stays_inside_a_turned_picture() {
        let start = fitted(frame([0.0, 0.0], [1000.0, 800.0]), LANDSCAPE, 15.0);

        for push in [[9000.0, 0.0], [0.0, -9000.0], [-9000.0, 9000.0]] {
            assert_inside(moved(start, LANDSCAPE, 15.0, push), LANDSCAPE, 15.0);
        }
    }

    #[test]
    fn a_dragged_corner_stops_at_the_edge_and_keeps_its_shape_and_opposite_corner() {
        let start = frame([0.0, 0.0], [600.0, 400.0]);
        let corner = Side { across: 1, down: 1 };

        let grown = resized(start, corner, [9000.0, 0.0], Some(1.5), LANDSCAPE, 0.0);

        assert_near(grown, frame([1200.0, 800.0], [1800.0, 1200.0]));
    }

    #[test]
    fn a_free_corner_keeps_growing_one_way_after_the_other_way_is_stopped() {
        let start = frame([2000.0, 0.0], [600.0, 400.0]);
        let corner = Side { across: 1, down: 1 };

        let grown = resized(start, corner, [1000.0, 300.0], None, LANDSCAPE, 0.0);

        assert_near(grown, frame([2200.0, 150.0], [800.0, 550.0]));
    }

    #[test]
    fn a_dragged_side_of_a_turned_picture_stays_inside_it() {
        let start = fitted(Frame::whole(LANDSCAPE), LANDSCAPE, -10.0);
        let start = moved(shaped(start, 1.0), LANDSCAPE, -10.0, [0.0, 0.0]);

        for side in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, -1), (-1, 1)] {
            let side = Side {
                across: side.0,
                down: side.1,
            };
            for drag in [[9000.0, 9000.0], [-9000.0, -9000.0]] {
                for ratio in [Some(1.0), None] {
                    let dragged = resized(start, side, drag, ratio, LANDSCAPE, -10.0);

                    assert_inside(dragged, LANDSCAPE, -10.0);
                    assert!(dragged.half[0] >= 8.0 - 0.01 && dragged.half[1] >= 8.0 - 0.01);
                }
            }
        }
    }

    #[test]
    fn the_whole_level_picture_is_no_crop() {
        let whole = Frame::whole(LANDSCAPE);

        assert_eq!(crop_of(whole, 0.0, Orientation::Normal, LANDSCAPE), None);
        let turned = fitted(whole, LANDSCAPE, 1.0);
        assert!(crop_of(turned, 1.0, Orientation::Normal, LANDSCAPE).is_some());
    }
}
