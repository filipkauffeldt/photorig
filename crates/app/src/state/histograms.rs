use cull_core::ImageId;

use rune::Pixels;

use super::State;
use crate::histogram::Histogram;
use crate::memory_choices::HistogramSource;

impl State {
    pub(super) fn want_histogram_of_cursor(&mut self) {
        let Some(photo) = self.current_photo() else {
            return;
        };
        let already_known = self.histograms.contains_key(&photo);
        if already_known || self.placeholders.contains(self.cursor) {
            return;
        }
        let shown = match self.histogram_source {
            HistogramSource::ShownPicture => self.picture_shown_of_cursor(),
            HistogramSource::File => None,
        };
        self.loader.want_histogram(self.cursor, shown);
    }

    fn picture_shown_of_cursor(&self) -> Option<Pixels> {
        let loupe_picture = (self.loupe.images.get(&self.cursor))
            .map(|image| image.textures.screen.clone())
            .filter(|picture| picture.size().0 > 0);
        loupe_picture.or_else(|| self.thumbnails.peek(self.cursor))
    }

    pub(crate) fn keep_histogram(&mut self, index: usize, histogram: Box<Histogram>) {
        if let Some(record) = self.records.get(index) {
            self.histograms.insert(record.id, *histogram);
        }
    }

    pub(crate) fn histogram_of(&self, photo: ImageId) -> Option<&Histogram> {
        self.histograms.get(&photo)
    }
}
