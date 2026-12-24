use photorig_meta::Crop;
use rune::Pixels;

use super::{Loupe, Photos, State};
use crate::crop_geometry::{FramedCrop, framed_crop};
use crate::loader::{Loader, ThumbnailCache};
use crate::zoom_geometry::Area;

#[derive(Clone, Copy)]
pub(crate) struct PictureSources<'a> {
    pub(crate) photos: &'a Photos,
    pub(crate) loupe: &'a Loupe,
    pub(crate) thumbnails: &'a ThumbnailCache,
    pub(crate) loader: &'a Loader,
    pub(crate) show_crop: bool,
}

impl PictureSources<'_> {
    pub(crate) fn has_no_thumbnail_of(&self, index: usize) -> bool {
        self.is_a_video_without_a_picture(index) || self.loader.is_unreadable(index)
    }

    pub(crate) fn has_nothing_to_show_of(&self, index: usize) -> bool {
        match self.photos.is_video(index) {
            true => self.is_a_video_without_a_picture(index),
            false => {
                self.photos.has_no_full_picture(index)
                    || (self.loader.is_unreadable(index)
                        && !self
                            .loupe
                            .images
                            .get(&index)
                            .is_some_and(|image| image.textures.screen.size().0 > 0))
            }
        }
    }

    pub(crate) fn shown_crop_of(&self, index: usize) -> Option<Crop> {
        (self.show_crop && !self.photos.is_video(index))
            .then(|| self.photos.crop_of(index))
            .flatten()
    }

    // How the crop of a photo lies in `area`, once its shape is known from a decoded picture.
    pub(crate) fn framed_crop_of(&self, index: usize, area: Area) -> Option<FramedCrop> {
        let crop = self.shown_crop_of(index)?;
        let aspect = self.decoded_aspect_of(index)?;
        framed_crop(crop, self.photos.orientation_of(index), aspect, area)
    }

    pub(crate) fn decoded_aspect_of(&self, index: usize) -> Option<f32> {
        let loupe_picture = self
            .loupe
            .images
            .get(&index)
            .map(|image| image.textures.screen.clone());
        let decoded = loupe_picture
            .and_then(|texture| aspect_of(&texture))
            .or_else(|| aspect_of(&self.thumbnails.peek(index)?))?;
        Some(self.turned_aspect(index, decoded))
    }

    pub(crate) fn turned_aspect(&self, index: usize, upright: f32) -> f32 {
        match self.photos.turns_of(index).swaps_sides() {
            true => 1.0 / upright,
            false => upright,
        }
    }

    fn is_a_video_without_a_picture(&self, index: usize) -> bool {
        self.photos.is_video(index) && self.loader.video_picture_size(index).is_none()
    }
}

impl State {
    pub(crate) fn picture_sources(&self) -> PictureSources<'_> {
        PictureSources {
            photos: &self.photos,
            loupe: &self.loupe,
            thumbnails: &self.thumbnails,
            loader: &self.loader,
            show_crop: self.settings.general.show_crop,
        }
    }
}

fn aspect_of(texture: &Pixels) -> Option<f32> {
    let (width, height) = texture.size();
    (width > 0 && height > 0).then(|| width as f32 / height as f32)
}
