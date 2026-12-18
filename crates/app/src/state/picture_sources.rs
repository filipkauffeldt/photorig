use super::{Loupe, Photos, State};
use crate::loader::ThumbnailCache;

#[derive(Clone, Copy)]
pub(crate) struct PictureSources<'a> {
    pub(crate) photos: &'a Photos,
    pub(crate) loupe: &'a Loupe,
    pub(crate) thumbnails: &'a ThumbnailCache,
}

impl State {
    pub(crate) fn picture_sources(&self) -> PictureSources<'_> {
        PictureSources {
            photos: &self.photos,
            loupe: &self.loupe,
            thumbnails: &self.thumbnails,
        }
    }
}
