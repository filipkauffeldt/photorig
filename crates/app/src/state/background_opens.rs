use photorig_core::ImageId;

use super::State;
use crate::metadata::{OpenWanted, OpeningSeveral};

const MOST_OPENED_ON_THE_UI_THREAD: usize = 8;

#[derive(Default)]
pub(super) struct BackgroundOpens {
    pub(super) selection: Option<OpeningSeveral>,
}

impl State {
    pub(super) fn open_without_blocking_beyond_a_few(
        &mut self,
        targets: &[usize],
    ) -> Option<OpeningSeveral> {
        let unopened = self.unopened_among(targets);
        let opening =
            match unopened.len() > MOST_OPENED_ON_THE_UI_THREAD && self.reads_in_the_background() {
                true => self.start_opening_in_background(&unopened),
                false => None,
            };
        if opening.is_none() {
            for index in unopened {
                self.open_fields_of(index);
            }
        }
        opening
    }

    fn unopened_among(&self, targets: &[usize]) -> Vec<usize> {
        targets
            .iter()
            .copied()
            .filter(|&index| !self.photos.placeholders().contains(index))
            .filter(|&index| {
                let photo: Option<ImageId> = self.photos.record(index).map(|record| record.id);
                photo.is_some_and(|photo| !self.metadata.is_open(photo))
            })
            .collect()
    }

    fn start_opening_in_background(&mut self, unopened: &[usize]) -> Option<OpeningSeveral> {
        let wanted = unopened
            .iter()
            .filter_map(|&index| self.photos.record(index))
            .map(|record| OpenWanted {
                photo: record.id,
                path: record.path.clone(),
                companion: record.companion.clone(),
            })
            .collect();
        self.metadata.open_several_in_background(wanted)
    }
}
