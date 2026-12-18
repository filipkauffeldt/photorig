use rune::{El, Pixels, SurfaceFit, el};

use super::marks::cover;
use crate::loader::ThumbnailCache;
use crate::state::{Loupe, Photos, QuarterTurns, State};

const ASSUMED_ASPECT: f32 = 1.5;

#[derive(Clone, Copy)]
pub(super) struct PictureSources<'a> {
    pub(super) photos: &'a Photos,
    pub(super) loupe: &'a Loupe,
    pub(super) thumbnails: &'a ThumbnailCache,
}

impl<'a> PictureSources<'a> {
    pub(super) fn of(state: &'a State) -> Self {
        Self {
            photos: &state.photos,
            loupe: &state.loupe,
            thumbnails: &state.thumbnails,
        }
    }
}

pub(super) fn shown_aspect(state: &State, index: usize) -> f32 {
    let pictures = PictureSources::of(state);
    decoded_shown_aspect(pictures, index).unwrap_or_else(|| {
        let upright = assumed_aspect(&state.photos, index);
        turned_aspect(&state.photos, index, upright)
    })
}

pub(super) fn decoded_shown_aspect(pictures: PictureSources, index: usize) -> Option<f32> {
    let loupe_picture = pictures
        .loupe
        .images
        .get(&index)
        .map(|image| image.textures.screen.clone());
    let decoded = loupe_picture
        .and_then(|texture| aspect_of(&texture))
        .or_else(|| aspect_of(&pictures.thumbnails.peek(index)?))?;
    Some(turned_aspect(pictures.photos, index, decoded))
}

fn turned_aspect(photos: &Photos, index: usize, upright: f32) -> f32 {
    match photos.turns_of(index).swaps_sides() {
        true => 1.0 / upright,
        false => upright,
    }
}

fn aspect_of(texture: &Pixels) -> Option<f32> {
    let (width, height) = texture.size();
    (width > 0 && height > 0).then(|| width as f32 / height as f32)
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
