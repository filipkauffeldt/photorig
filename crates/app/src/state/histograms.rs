use cull_core::ImageId;

use super::State;
use crate::histogram::Histogram;

impl State {
    pub(super) fn want_histogram_of_cursor(&mut self) {
        let Some(photo) = self.current_photo() else {
            return;
        };
        let already_known = self.histograms.contains_key(&photo);
        if already_known || self.placeholders.contains(self.cursor) {
            return;
        }
        let shown = crate::trial::histogram_from_the_shown_picture()
            .then(|| self.picture_shown_of_cursor())
            .flatten();
        self.loader.want_histogram(self.cursor, shown);
    }

    pub(crate) fn keep_histogram(&mut self, index: usize, histogram: Box<Histogram>) {
        if let Some(record) = self.records.get(index) {
            self.histograms.insert(record.id, *histogram);
        }
    }

    fn picture_shown_of_cursor(&self) -> Option<rune::Pixels> {
        let loupe_picture = self
            .loupe
            .images
            .get(&self.cursor)
            .map(|image| image.textures.screen.clone());
        loupe_picture
            .filter(|picture| picture.size().0 > 0)
            .or_else(|| self.thumbnails.peek(self.cursor))
    }

    pub(crate) fn histogram_bytes(&self) -> usize {
        self.histograms.len() * std::mem::size_of::<(ImageId, Histogram)>()
    }

    pub(crate) fn histogram_of(&self, photo: ImageId) -> Option<&Histogram> {
        self.histograms.get(&photo)
    }
}
