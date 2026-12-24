use crate::theme::{size, space};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spot(pub(crate) [f32; 2]);

impl Spot {
    pub(crate) const MIDDLE: Self = Self([0.5, 0.5]);
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    pub(crate) origin: [f32; 2],
    pub(crate) size: [f32; 2],
}

pub(crate) fn fitted_area([width, height]: [f32; 2]) -> Area {
    Area {
        origin: [size::SHEET_PAD, space::XS],
        size: [
            (width - 2.0 * size::SHEET_PAD).max(0.0),
            (height - space::XS - space::L).max(0.0),
        ],
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Viewport {
    pub(crate) size: [f32; 2],
    fitted: Area,
}

impl Viewport {
    pub(crate) fn stage(size: [f32; 2]) -> Self {
        Self {
            size,
            fitted: fitted_area(size),
        }
    }

    pub(crate) fn pane(size: [f32; 2]) -> Self {
        Self {
            size,
            fitted: Area {
                origin: [0.0, 0.0],
                size,
            },
        }
    }

    pub(crate) fn fitted(&self) -> Area {
        self.fitted
    }

    pub(crate) fn middle(&self) -> [f32; 2] {
        [self.size[0] / 2.0, self.size[1] / 2.0]
    }
}

pub(crate) fn fit_level(picture_at_actual_size: [f32; 2], viewport: Viewport) -> f32 {
    let area = viewport.fitted;
    (area.size[0] / picture_at_actual_size[0]).min(area.size[1] / picture_at_actual_size[1])
}

pub(crate) fn picture_origin(spot: Spot, picture: [f32; 2], viewport: Viewport) -> [f32; 2] {
    let area = viewport.fitted;
    std::array::from_fn(|axis| {
        let area_middle = area.origin[axis] + area.size[axis] / 2.0;
        origin_on_axis(
            spot.0[axis],
            picture[axis],
            viewport.size[axis],
            area_middle,
        )
    })
}

pub(crate) fn spot_after_pan(
    spot: Spot,
    travel: [f32; 2],
    picture: [f32; 2],
    viewport: Viewport,
) -> Spot {
    let origin = picture_origin(spot, picture, viewport);
    Spot(std::array::from_fn(|axis| {
        let wanted_origin = origin[axis] + travel[axis];
        spot_showing_origin_on_axis(
            wanted_origin,
            spot.0[axis],
            picture[axis],
            viewport.size[axis],
        )
    }))
}

pub(crate) fn spot_keeping_anchor(
    spot: Spot,
    anchor: [f32; 2],
    from_picture: [f32; 2],
    to_picture: [f32; 2],
    viewport: Viewport,
) -> Spot {
    let origin = picture_origin(spot, from_picture, viewport);
    let anchored_point =
        std::array::from_fn(|axis| (anchor[axis] - origin[axis]) / from_picture[axis]);
    spot_with_point_at(spot, anchored_point, anchor, to_picture, viewport)
}

// `point` is in fractions of the picture's sides.
pub(crate) fn spot_with_point_at(
    spot: Spot,
    point: [f32; 2],
    anchor: [f32; 2],
    to_picture: [f32; 2],
    viewport: Viewport,
) -> Spot {
    Spot(std::array::from_fn(|axis| {
        let wanted_origin = anchor[axis] - point[axis] * to_picture[axis];
        spot_showing_origin_on_axis(
            wanted_origin,
            spot.0[axis],
            to_picture[axis],
            viewport.size[axis],
        )
    }))
}

fn origin_on_axis(spot: f32, picture: f32, stage: f32, area_middle: f32) -> f32 {
    let slack = stage - picture;
    match picture > stage {
        true => (stage / 2.0 - spot * picture).clamp(slack, 0.0),
        false => (area_middle - picture / 2.0).clamp(0.0, slack),
    }
}

fn spot_showing_origin_on_axis(wanted_origin: f32, spot: f32, picture: f32, stage: f32) -> f32 {
    if picture <= stage {
        return spot;
    }
    let origin = wanted_origin.clamp(stage - picture, 0.0);
    (stage / 2.0 - origin) / picture
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGE: [f32; 2] = [1000.0, 600.0];
    const LARGE: [f32; 2] = [6000.0, 4000.0];

    fn stage() -> Viewport {
        Viewport::stage(STAGE)
    }

    fn fraction_under(anchor: [f32; 2], spot: Spot, picture: [f32; 2]) -> [f32; 2] {
        let origin = picture_origin(spot, picture, stage());
        std::array::from_fn(|axis| (anchor[axis] - origin[axis]) / picture[axis])
    }

    #[test]
    fn a_picture_at_fit_sits_in_the_middle_of_the_fitted_area() {
        let level = fit_level(LARGE, stage());
        let picture = [LARGE[0] * level, LARGE[1] * level];
        let area = fitted_area(STAGE);

        let origin = picture_origin(Spot([0.9, 0.1]), picture, stage());

        assert_eq!(picture[1], area.size[1]);
        assert_eq!(origin[1], area.origin[1]);
        assert!((origin[0] + picture[0] / 2.0 - STAGE[0] / 2.0).abs() < 0.001);
    }

    #[test]
    fn a_picture_smaller_than_a_pane_sits_in_its_middle() {
        let pane = Viewport::pane([400.0, 600.0]);

        let origin = picture_origin(Spot([0.9, 0.1]), [200.0, 100.0], pane);

        assert_eq!(origin, [100.0, 250.0]);
    }

    #[test]
    fn a_spot_near_an_edge_shows_that_edge_and_no_gap() {
        assert_eq!(
            picture_origin(Spot([0.0, 1.0]), LARGE, stage()),
            [0.0, -3400.0]
        );
    }

    #[test]
    fn panning_moves_the_picture_with_the_pointer_and_stops_at_its_edge() {
        let panned = spot_after_pan(Spot::MIDDLE, [100.0, -50.0], LARGE, stage());
        let pushed_far = spot_after_pan(panned, [1.0e6, 0.0], LARGE, stage());
        let pulled_back = spot_after_pan(pushed_far, [-10.0, 0.0], LARGE, stage());

        assert_eq!(picture_origin(panned, LARGE, stage()), [-2400.0, -1750.0]);
        assert_eq!(picture_origin(pushed_far, LARGE, stage())[0], 0.0);
        assert!((picture_origin(pulled_back, LARGE, stage())[0] + 10.0).abs() < 0.001);
    }

    #[test]
    fn panning_leaves_the_spot_alone_along_a_side_that_already_fits() {
        let narrow = [400.0, 2000.0];

        let panned = spot_after_pan(Spot([0.8, 0.5]), [100.0, 100.0], narrow, stage());

        assert_eq!(panned.0[0], 0.8);
        assert!(panned.0[1] < 0.5);
    }

    #[test]
    fn zooming_keeps_the_anchored_point_of_the_picture_where_it_was() {
        let anchor = [700.0, 200.0];
        let larger = [9000.0, 6000.0];
        let before = fraction_under(anchor, Spot([0.4, 0.6]), LARGE);

        let spot = spot_keeping_anchor(Spot([0.4, 0.6]), anchor, LARGE, larger, stage());

        let after = fraction_under(anchor, spot, larger);
        assert!((before[0] - after[0]).abs() < 1.0e-5);
        assert!((before[1] - after[1]).abs() < 1.0e-5);
    }
}
