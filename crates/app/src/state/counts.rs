use std::collections::BTreeMap;

use cull_core::ImageRecord;

use super::filter::FILTERED_MINIMUM_RATING;
use super::{Filter, Placeholders, State};
use crate::metadata::EditedPhotos;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct LibraryCounts {
    pub(crate) in_scope: usize,
    pub(crate) tagged_in_scope: usize,
    pub(crate) rated_in_scope: usize,
    pub(crate) tagged: usize,
    pub(crate) by_camera: BTreeMap<String, usize>,
}

impl LibraryCounts {
    pub(crate) fn of(
        records: &[ImageRecord],
        placeholders: &Placeholders,
        filter: &Filter,
        metadata: &EditedPhotos,
    ) -> Self {
        let mut counts = Self::default();
        for (index, record) in records.iter().enumerate() {
            counts.tagged += usize::from(record.tagged);
            if let Some(model) = &record.camera.model {
                counts.count_camera(model);
            }
            if !placeholders.is_withdrawn(index) && filter.is_in_scope(record, metadata) {
                counts.in_scope += 1;
                counts.tagged_in_scope += usize::from(record.tagged);
                counts.rated_in_scope += usize::from(record.rating >= FILTERED_MINIMUM_RATING);
            }
        }
        counts
    }
}

impl LibraryCounts {
    fn count_camera(&mut self, model: &str) {
        match self.by_camera.get_mut(model) {
            Some(count) => *count += 1,
            None => {
                self.by_camera.insert(model.to_owned(), 1);
            }
        }
    }
}

impl State {
    pub(crate) fn refresh_counts(&mut self) {
        self.counts = LibraryCounts::of(
            &self.records,
            &self.placeholders,
            &self.filter,
            &self.metadata,
        );
        self.counts_stale = false;
    }
}

#[cfg(test)]
mod tests {
    use cull_core::Rating;

    use super::*;
    use crate::metadata::MemoryStore;
    use crate::state::tests::record_named;

    #[test]
    fn counts_what_the_filter_scope_shows_and_every_camera() {
        let mut tagged_d5 = record_named("a.NEF");
        tagged_d5.tagged = true;
        tagged_d5.camera.model = Some("NIKON D5".into());
        let mut rated_z6 = record_named("b.NEF");
        rated_z6.rating = Rating(4);
        rated_z6.camera.model = Some("NIKON Z 6".into());
        let records = [tagged_d5, rated_z6, record_named("c.NEF")];
        let only_d5 = Filter {
            camera: Some("NIKON D5".into()),
            ..Filter::default()
        };

        let counts = LibraryCounts::of(
            &records,
            &Placeholders::default(),
            &only_d5,
            &EditedPhotos::new(MemoryStore::default()),
        );

        assert_eq!(
            (
                counts.in_scope,
                counts.tagged_in_scope,
                counts.rated_in_scope
            ),
            (1, 1, 0)
        );
        assert_eq!(counts.tagged, 1);
        assert_eq!(counts.by_camera["NIKON D5"], 1);
        assert_eq!(counts.by_camera["NIKON Z 6"], 1);
    }
}
