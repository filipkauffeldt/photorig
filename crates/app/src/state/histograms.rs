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
        self.loader.want_histogram(self.cursor);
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
