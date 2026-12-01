use std::borrow::Cow;

use cull_core::{ColorLabel, ImageRecord, Rating};

use crate::metadata::EditedPhotos;

pub(crate) const FILTERED_MINIMUM_RATING: Rating = Rating(3);

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Filter {
    pub(crate) tagged_only: bool,
    pub(crate) rated_only: bool,
    pub(crate) labels: Vec<ColorLabel>,
    pub(crate) camera: Option<String>,
    pub(crate) search_text: String,
}

impl Filter {
    pub(crate) fn matches(&self, record: &ImageRecord, metadata: &EditedPhotos) -> bool {
        self.is_in_scope(record, metadata) && self.passes_marks(record)
    }

    pub(crate) fn is_in_scope(&self, record: &ImageRecord, metadata: &EditedPhotos) -> bool {
        self.is_from_chosen_camera(record) && self.matches_search(record, metadata)
    }

    pub(crate) fn searches(&self) -> bool {
        !self.search_text.is_empty()
    }

    pub(crate) fn filters_marks(&self) -> bool {
        self.tagged_only || self.rated_only || !self.labels.is_empty()
    }

    pub(crate) fn clear_mark_filters(&mut self) {
        self.tagged_only = false;
        self.rated_only = false;
        self.labels.clear();
    }

    pub(crate) fn toggle_label(&mut self, label: ColorLabel) {
        match self.labels.iter().position(|&chosen| chosen == label) {
            Some(position) => {
                self.labels.remove(position);
            }
            None => self.labels.push(label),
        }
    }

    pub(crate) fn toggle_camera(&mut self, camera: &str) {
        self.camera = match self.camera.as_deref() == Some(camera) {
            true => None,
            false => Some(camera.to_owned()),
        };
    }

    fn passes_marks(&self, record: &ImageRecord) -> bool {
        let tag_passes = !self.tagged_only || record.tagged;
        let rating_passes = !self.rated_only || record.rating >= FILTERED_MINIMUM_RATING;
        let label_passes = self.labels.is_empty()
            || record
                .label
                .is_some_and(|label| self.labels.contains(&label));
        tag_passes && rating_passes && label_passes
    }

    fn is_from_chosen_camera(&self, record: &ImageRecord) -> bool {
        self.camera
            .as_ref()
            .is_none_or(|camera| record.camera.model.as_ref() == Some(camera))
    }

    fn matches_search(&self, record: &ImageRecord, metadata: &EditedPhotos) -> bool {
        if !self.searches() {
            return true;
        }
        let wanted = self.search_text.to_lowercase();
        searchable_texts(record, metadata).any(|text| text.to_lowercase().contains(&wanted))
    }
}

fn searchable_texts<'a>(
    record: &'a ImageRecord,
    metadata: &'a EditedPhotos,
) -> impl Iterator<Item = Cow<'a, str>> {
    let file_name = record.path.file_name().map(|name| name.to_string_lossy());
    file_name
        .into_iter()
        .chain(std::iter::once(metadata.search_text(record.id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cull_core::ImageId;

    use crate::metadata::MemoryStore;
    use crate::state::tests::record_named;

    #[test]
    fn combines_tag_rating_and_label_filters() {
        let mut record = record_named("a.NEF");
        record.tagged = true;
        record.rating = Rating(4);
        record.label = Some(ColorLabel::Red);
        let mut filter = Filter {
            tagged_only: true,
            rated_only: true,
            ..Filter::default()
        };
        filter.toggle_label(ColorLabel::Green);

        let metadata = EditedPhotos::new(MemoryStore::default());

        assert!(!filter.matches(&record, &metadata));
        filter.toggle_label(ColorLabel::Red);
        assert!(filter.matches(&record, &metadata));
        record.rating = Rating(2);
        assert!(!filter.matches(&record, &metadata));
    }

    #[test]
    fn searches_file_names_without_regard_to_case() {
        let filter = Filter {
            search_text: "dsc_12".into(),
            ..Filter::default()
        };

        let metadata = EditedPhotos::new(MemoryStore::default());

        assert!(filter.matches(&record_named("DSC_1234.NEF"), &metadata));
        assert!(!filter.matches(&record_named("DSC_2234.NEF"), &metadata));
    }

    #[test]
    fn searches_the_caption_and_keywords_of_open_and_scanned_photos() {
        let mut metadata = EditedPhotos::new(MemoryStore::default());
        let mut captioned = record_named("a.NEF");
        captioned.id = ImageId(1);
        metadata.open(captioned.id, &captioned.path).unwrap();
        metadata
            .unsaved_fields_mut(captioned.id)
            .unwrap()
            .description = Some("Away fans arrive".into());
        let mut keyworded = record_named("b.NEF");
        keyworded.id = ImageId(2);
        metadata.note_scanned_search_text(keyworded.id, "derby\nteam bus".into());
        let by_caption = Filter {
            search_text: "AWAY".into(),
            ..Filter::default()
        };
        let by_keyword = Filter {
            search_text: "team bus".into(),
            ..Filter::default()
        };

        assert!(by_caption.matches(&captioned, &metadata));
        assert!(!by_caption.matches(&keyworded, &metadata));
        assert!(by_keyword.matches(&keyworded, &metadata));
        assert!(!by_keyword.matches(&captioned, &metadata));
    }
}
