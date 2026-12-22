use photorig_core::is_video_path;

use super::{Loupe, Photos, State};
use crate::loader::{Loader, ThumbnailCache};

#[derive(Clone, Copy)]
pub(crate) struct PictureSources<'a> {
    pub(crate) photos: &'a Photos,
    pub(crate) loupe: &'a Loupe,
    pub(crate) thumbnails: &'a ThumbnailCache,
    pub(crate) loader: &'a Loader,
}

impl PictureSources<'_> {
    pub(crate) fn is_video(&self, index: usize) -> bool {
        self.photos
            .record(index)
            .is_some_and(|record| is_video_path(&record.path))
    }

    pub(crate) fn has_no_thumbnail_of(&self, index: usize) -> bool {
        self.is_video(index) || self.loader.is_unreadable(index)
    }

    pub(crate) fn has_nothing_to_show_of(&self, index: usize) -> bool {
        self.has_no_thumbnail_of(index)
            && !self
                .loupe
                .images
                .get(&index)
                .is_some_and(|image| image.textures.screen.size().0 > 0)
    }
}

impl State {
    pub(crate) fn picture_sources(&self) -> PictureSources<'_> {
        PictureSources {
            photos: &self.photos,
            loupe: &self.loupe,
            thumbnails: &self.thumbnails,
            loader: &self.loader,
        }
    }
}
