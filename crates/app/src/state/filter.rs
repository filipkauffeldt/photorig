use std::borrow::Cow;

use photorig_core::ImageRecord;
use rune::Tx;

use super::{MarkFilter, State};
use crate::metadata::EditedPhotos;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Filter {
    pub(crate) marks: MarkFilter,
    pub(crate) camera: Option<String>,
    pub(crate) search_text: String,
}

impl Filter {
    pub(crate) fn matches(&self, record: &ImageRecord, metadata: &EditedPhotos) -> bool {
        self.is_in_scope(record, metadata) && self.marks.shows(record)
    }

    pub(crate) fn is_in_scope(&self, record: &ImageRecord, metadata: &EditedPhotos) -> bool {
        self.is_from_chosen_camera(record) && self.matches_search(record, metadata)
    }

    pub(crate) fn searches(&self) -> bool {
        !self.search_text.is_empty()
    }

    pub(crate) fn filters_marks(&self) -> bool {
        self.marks.hides_something()
    }

    pub(crate) fn clear_mark_filters(&mut self) {
        self.marks = MarkFilter::default();
    }

    pub(crate) fn toggle_camera(&mut self, camera: &str) {
        self.camera = match self.camera.as_deref() == Some(camera) {
            true => None,
            false => Some(camera.to_owned()),
        };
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

impl State {
    pub(crate) fn change_mark_filter(
        &mut self,
        change: impl FnOnce(&mut MarkFilter),
        transaction: &mut Tx,
    ) {
        change(&mut self.filter.marks);
        self.refresh_order(transaction);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photorig_core::ImageId;

    use crate::metadata::MemoryStore;
    use crate::state::tests::record_named;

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
        metadata.open(captioned.id, &captioned.path, None).unwrap();
        metadata
            .unsaved_fields_mut(captioned.id)
            .unwrap()
            .description = Some("Away fans arrive".into());
        let mut keyworded = record_named("b.NEF");
        keyworded.id = ImageId(2);
        let scanned = photorig_core::MetadataFields {
            keywords: vec!["derby".into(), "team bus".into()],
            ..photorig_core::MetadataFields::default()
        };
        metadata.note_scanned_fields(keyworded.id, scanned);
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
