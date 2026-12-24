use rune::{El, Pixels, SurfaceFit, el};

use super::marks::cover;
use crate::crop_geometry::framed_crop;
use crate::state::{Photos, PictureSources, QuarterTurns};
use crate::zoom_geometry::Area;

pub(super) const ASSUMED_ASPECT: f32 = 1.5;

pub(super) fn shown_aspect(pictures: PictureSources, index: usize) -> f32 {
    pictures.decoded_aspect_of(index).unwrap_or_else(|| {
        let upright = assumed_aspect(pictures.photos, index);
        pictures.turned_aspect(index, upright)
    })
}

// The shape a fitted picture takes: its crop's, where only that is shown.
pub(super) fn framed_aspect(pictures: PictureSources, index: usize) -> f32 {
    let whole = shown_aspect(pictures, index);
    let area = Area {
        origin: [0.0, 0.0],
        size: [whole, 1.0],
    };
    let cropped = pictures
        .shown_crop_of(index)
        .and_then(|crop| framed_crop(crop, pictures.photos.orientation_of(index), whole, area));
    cropped.map_or(whole, |framed| framed.frame.size[0] / framed.frame.size[1])
}

pub(super) fn fitted_size(aspect: f32, width: f32, height: f32) -> (f32, f32) {
    match width / height.max(1.0) > aspect {
        true => ((height * aspect).floor(), height),
        false => (width, (width / aspect).floor()),
    }
}

fn assumed_aspect(photos: &Photos, index: usize) -> f32 {
    let is_portrait = photos
        .record(index)
        .is_some_and(|record| record.orientation.swaps_dimensions());
    match is_portrait {
        true => 1.0 / ASSUMED_ASPECT,
        false => ASSUMED_ASPECT,
    }
}

pub(super) fn turned_picture(
    pixels: &Pixels,
    turns: QuarterTurns,
    frame_width: f32,
    frame_height: f32,
) -> El {
    if !turns.swaps_sides() {
        return cover()
            .pixels_fit(pixels, SurfaceFit::Fit)
            .rotate(turns.clockwise_radians());
    }
    el().size(frame_height, frame_width)
        .absolute(
            (frame_width - frame_height) / 2.0,
            (frame_height - frame_width) / 2.0,
        )
        .pixels_fit(pixels, SurfaceFit::Fit)
        .rotate(turns.clockwise_radians())
}
