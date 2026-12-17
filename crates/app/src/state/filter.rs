use std::borrow::Cow;

use photorig_core::ImageRecord;
use rune::{TextEdit, Tx};

use super::{MarkFilter, Search, State, Uploads};
use crate::metadata::EditedPhotos;
use crate::saved_filters::SentFilter;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Filter {
    pub(crate) marks: MarkFilter,
    pub(crate) sent: SentFilter,
    pub(crate) camera: Option<String>,
    pub(crate) search_text: String,
}

impl Filter {
    pub(crate) fn matches(
        &self,
        record: &ImageRecord,
        metadata: &EditedPhotos,
        uploads: &Uploads,
    ) -> bool {
        self.is_in_scope(record, metadata, uploads) && self.marks.shows(record)
    }

    pub(crate) fn is_in_scope(
        &self,
        record: &ImageRecord,
        metadata: &EditedPhotos,
        uploads: &Uploads,
    ) -> bool {
        self.is_from_chosen_camera(record)
            && self.matches_search(record, metadata)
            && self.sent.matches(uploads.mark_of(&record.path))
    }

    pub(crate) fn searches(&self) -> bool {
        !self.search_text.is_empty()
    }

    pub(crate) fn filters_marks(&self) -> bool {
        self.marks.hides_something()
    }

    pub(crate) fn filters_sent(&self) -> bool {
        !self.sent.is_any()
    }

    pub(crate) fn clear_mark_filters(&mut self) {
        self.marks = MarkFilter::default();
    }

    pub(crate) fn same_effect(&self, other: &Self) -> bool {
        self.marks.same_effect(&other.marks)
            && self.sent == other.sent
            && self.camera == other.camera
            && self.search_text == other.search_text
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
        change(&mut self.browsing.filter.marks);
        self.refresh_order(transaction);
    }

    pub(crate) fn apply_saved_filter(&mut self, position: usize, transaction: &mut Tx) {
        let Some(saved) = self.settings.saved_filters.get(position) else {
            return;
        };
        self.browsing.filter = match saved.matches_active(&self.browsing.filter) {
            true => Filter::default(),
            false => saved.to_filter(),
        };
        self.sync_search_field_with_filter(transaction);
        self.refresh_order(transaction);
    }

    pub(crate) fn clear_sent_filter(&mut self, transaction: &mut Tx) {
        self.browsing.filter.sent = SentFilter::Any;
        self.refresh_order(transaction);
    }

    fn sync_search_field_with_filter(&mut self, transaction: &mut Tx) {
        match self.browsing.filter.searches() {
            true => {
                self.browsing.search = Search {
                    open: true,
                    edit: TextEdit::new(&self.browsing.filter.search_text),
                };
            }
            false => {
                self.browsing.search = Search::default();
                transaction.blur();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photorig_core::ImageId;

    use crate::metadata::MemoryStore;
    use crate::state::UploadMark;
    use crate::state::tests::record_named;

    #[test]
    fn searches_file_names_without_regard_to_case() {
        let filter = Filter {
            search_text: "dsc_12".into(),
            ..Filter::default()
        };

        let metadata = EditedPhotos::new(MemoryStore::default());
        let uploads = Uploads::new();

        assert!(filter.matches(&record_named("DSC_1234.NEF"), &metadata, &uploads));
        assert!(!filter.matches(&record_named("DSC_2234.NEF"), &metadata, &uploads));
    }

    #[test]
    fn searches_the_caption_and_keywords_of_open_and_scanned_photos() {
        let mut metadata = EditedPhotos::new(MemoryStore::default());
        let uploads = Uploads::new();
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

        assert!(by_caption.matches(&captioned, &metadata, &uploads));
        assert!(!by_caption.matches(&keyworded, &metadata, &uploads));
        assert!(by_keyword.matches(&keyworded, &metadata, &uploads));
        assert!(!by_keyword.matches(&captioned, &metadata, &uploads));
    }

    #[test]
    fn filters_photos_by_sent_status() {
        let metadata = EditedPhotos::new(MemoryStore::default());
        let mut uploads = Uploads::new();
        let sent_photo = record_named("sent.NEF");
        let failed_photo = record_named("failed.NEF");
        let unsent_photo = record_named("unsent.NEF");
        uploads.set_mark(sent_photo.path.clone(), UploadMark::Sent);
        uploads.set_mark(failed_photo.path.clone(), UploadMark::Failed);

        let sent_only = Filter {
            sent: SentFilter::Sent,
            ..Filter::default()
        };
        let unsent_only = Filter {
            sent: SentFilter::Unsent,
            ..Filter::default()
        };
        let failed_only = Filter {
            sent: SentFilter::Failed,
            ..Filter::default()
        };

        assert!(sent_only.matches(&sent_photo, &metadata, &uploads));
        assert!(!sent_only.matches(&unsent_photo, &metadata, &uploads));
        assert!(unsent_only.matches(&unsent_photo, &metadata, &uploads));
        assert!(unsent_only.matches(&failed_photo, &metadata, &uploads));
        assert!(!unsent_only.matches(&sent_photo, &metadata, &uploads));
        assert!(failed_only.matches(&failed_photo, &metadata, &uploads));
        assert!(!failed_only.matches(&sent_photo, &metadata, &uploads));
    }
}
