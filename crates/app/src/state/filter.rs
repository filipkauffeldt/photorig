use photorig_core::ImageRecord;
use rune::Tx;

use super::detail_filters::PreparedDetails;
use super::{DetailFilters, MarkFilter, RangeBound, State, UploadMarks};
use crate::metadata::EditedPhotos;
use crate::saved_filters::SentFilter;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Filter {
    pub(crate) marks: MarkFilter,
    pub(crate) sent: SentFilter,
    pub(crate) camera: Option<String>,
    pub(crate) details: DetailFilters,
    pub(crate) search_text: String,
}

pub(crate) struct PreparedFilter<'filter> {
    filter: &'filter Filter,
    lowercase_search_text: String,
    details: PreparedDetails<'filter>,
}

impl PreparedFilter<'_> {
    pub(crate) fn matches(
        &self,
        record: &ImageRecord,
        metadata: &EditedPhotos,
        upload_marks: &UploadMarks,
    ) -> bool {
        self.is_in_scope(record, metadata, upload_marks) && self.filter.marks.shows(record)
    }

    pub(crate) fn is_in_scope(
        &self,
        record: &ImageRecord,
        metadata: &EditedPhotos,
        upload_marks: &UploadMarks,
    ) -> bool {
        self.filter.is_from_chosen_camera(record)
            && self
                .details
                .includes(record, || metadata.is_captionless(record.id))
            && self.matches_search(record, metadata)
            && self.filter.sent.matches(upload_marks.mark_of(&record.path))
    }

    fn matches_search(&self, record: &ImageRecord, metadata: &EditedPhotos) -> bool {
        if self.lowercase_search_text.is_empty() {
            return true;
        }
        file_name_contains(record, &self.lowercase_search_text)
            || metadata
                .search_text(record.id)
                .contains(&self.lowercase_search_text)
    }
}

impl Filter {
    pub(crate) fn prepared(&self) -> PreparedFilter<'_> {
        PreparedFilter {
            filter: self,
            lowercase_search_text: self.search_text.to_lowercase(),
            details: self.details.prepared(),
        }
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

    pub(crate) fn clear_header_filters(&mut self) {
        self.marks = MarkFilter::default();
        self.details = DetailFilters::default();
    }

    pub(crate) fn has_header_filters(&self) -> bool {
        self.filters_marks() || !self.details.is_unused()
    }

    pub(crate) fn switch_header_filters_off(&mut self) {
        self.marks.switch_every_group_off();
        self.details = DetailFilters::default();
    }

    pub(crate) fn same_effect(&self, other: &Self) -> bool {
        self.marks.same_effect(&other.marks)
            && self.sent == other.sent
            && self.camera == other.camera
            && self.details.same_effect(&other.details)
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
}

fn file_name_contains(record: &ImageRecord, lowercase_wanted: &str) -> bool {
    let Some(file_name) = record.path.file_name() else {
        return false;
    };
    let file_name = file_name.to_string_lossy();
    match file_name.is_ascii() {
        true => contains_ignoring_ascii_case(file_name.as_bytes(), lowercase_wanted.as_bytes()),
        false => file_name.to_lowercase().contains(lowercase_wanted),
    }
}

fn contains_ignoring_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    debug_assert!(!needle.is_empty(), "windows(0) panics");
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

impl State {
    pub(crate) fn change_mark_filter(
        &mut self,
        change: impl FnOnce(&mut MarkFilter),
        transaction: &mut Tx,
    ) {
        self.browsing.change_mark_filter(change);
        self.refresh_order(transaction);
    }

    pub(crate) fn apply_saved_filter(&mut self, position: usize, transaction: &mut Tx) {
        let Some(saved) = self.settings.saved_filters.get(position) else {
            return;
        };
        self.browsing.toggle_saved_filter(saved);
        if !self.browsing.filter().searches() {
            transaction.blur();
        }
        self.refresh_order(transaction);
    }

    pub(crate) fn clear_header_filters(&mut self, transaction: &mut Tx) {
        self.browsing.clear_header_filters();
        self.refresh_order(transaction);
    }

    pub(crate) fn switch_header_filters_off(&mut self, transaction: &mut Tx) {
        self.browsing.switch_header_filters_off();
        self.refresh_order(transaction);
    }

    pub(crate) fn clear_detail_filters(&mut self, transaction: &mut Tx) {
        self.browsing.clear_detail_filters();
        self.refresh_order(transaction);
    }

    pub(crate) fn toggle_lens_filter(&mut self, lens: &str, transaction: &mut Tx) {
        self.browsing.toggle_lens_filter(lens);
        self.refresh_order(transaction);
    }

    pub(crate) fn toggle_no_caption_filter(&mut self, transaction: &mut Tx) {
        self.browsing.toggle_no_caption_filter();
        self.refresh_order(transaction);
    }

    pub(crate) fn filter_by_range_field(&mut self, bound: RangeBound, transaction: &mut Tx) {
        self.browsing.filter_by_the_typed_bound(bound);
        self.refresh_order(transaction);
    }

    pub(crate) fn toggle_camera_filter(&mut self, camera: &str, transaction: &mut Tx) {
        self.browsing.toggle_camera_filter(camera);
        self.refresh_order(transaction);
    }

    pub(crate) fn clear_camera_filter(&mut self, transaction: &mut Tx) {
        self.browsing.stop_filtering_by_camera();
        self.refresh_order(transaction);
    }

    pub(crate) fn clear_sent_filter(&mut self, transaction: &mut Tx) {
        self.browsing.stop_filtering_by_sent_status();
        self.refresh_order(transaction);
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
        let upload_marks = UploadMarks::default();

        assert!(
            filter
                .prepared()
                .matches(&record_named("DSC_1234.NEF"), &metadata, &upload_marks)
        );
        assert!(!filter.prepared().matches(
            &record_named("DSC_2234.NEF"),
            &metadata,
            &upload_marks
        ));
    }

    #[test]
    fn searches_the_caption_and_keywords_of_open_and_scanned_photos() {
        let mut metadata = EditedPhotos::new(MemoryStore::default());
        let upload_marks = UploadMarks::default();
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

        assert!(
            by_caption
                .prepared()
                .matches(&captioned, &metadata, &upload_marks)
        );
        assert!(
            !by_caption
                .prepared()
                .matches(&keyworded, &metadata, &upload_marks)
        );
        assert!(
            by_keyword
                .prepared()
                .matches(&keyworded, &metadata, &upload_marks)
        );
        assert!(
            !by_keyword
                .prepared()
                .matches(&captioned, &metadata, &upload_marks)
        );
    }

    #[test]
    fn searches_non_ascii_file_names_without_regard_to_case() {
        let filter = Filter {
            search_text: "ÄRGER".into(),
            ..Filter::default()
        };
        let metadata = EditedPhotos::new(MemoryStore::default());
        let upload_marks = UploadMarks::default();

        assert!(
            filter
                .prepared()
                .matches(&record_named("ärger_01.NEF"), &metadata, &upload_marks)
        );
        assert!(
            filter
                .prepared()
                .matches(&record_named("ÄRGER_02.NEF"), &metadata, &upload_marks)
        );
        assert!(!filter.prepared().matches(
            &record_named("arger_03.NEF"),
            &metadata,
            &upload_marks
        ));
    }

    #[test]
    fn follows_the_caption_of_an_open_photo_as_it_is_edited() {
        let mut metadata = EditedPhotos::new(MemoryStore::default());
        let upload_marks = UploadMarks::default();
        let record = record_named("a.NEF");
        metadata.open(record.id, &record.path, None).unwrap();
        let caption = |text: &str| photorig_core::MetadataFields {
            description: Some(text.into()),
            ..photorig_core::MetadataFields::default()
        };
        let by_derby = Filter {
            search_text: "DERBY".into(),
            ..Filter::default()
        };
        let by_final = Filter {
            search_text: "final".into(),
            ..Filter::default()
        };

        metadata.write(vec![(record.id, caption("Derby day"))]);
        let found_derby_after_first_edit =
            by_derby
                .prepared()
                .matches(&record, &metadata, &upload_marks);
        metadata.write(vec![(record.id, caption("Cup Final"))]);

        assert!(found_derby_after_first_edit);
        assert!(
            !by_derby
                .prepared()
                .matches(&record, &metadata, &upload_marks)
        );
        assert!(
            by_final
                .prepared()
                .matches(&record, &metadata, &upload_marks)
        );
    }

    #[test]
    fn filters_photos_by_sent_status() {
        let metadata = EditedPhotos::new(MemoryStore::default());
        let mut upload_marks = UploadMarks::default();
        let sent_photo = record_named("sent.NEF");
        let failed_photo = record_named("failed.NEF");
        let unsent_photo = record_named("unsent.NEF");
        upload_marks.set_mark(sent_photo.path.clone(), UploadMark::Sent);
        upload_marks.set_mark(failed_photo.path.clone(), UploadMark::Failed);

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

        assert!(
            sent_only
                .prepared()
                .matches(&sent_photo, &metadata, &upload_marks)
        );
        assert!(
            !sent_only
                .prepared()
                .matches(&unsent_photo, &metadata, &upload_marks)
        );
        assert!(
            unsent_only
                .prepared()
                .matches(&unsent_photo, &metadata, &upload_marks)
        );
        assert!(
            unsent_only
                .prepared()
                .matches(&failed_photo, &metadata, &upload_marks)
        );
        assert!(
            !unsent_only
                .prepared()
                .matches(&sent_photo, &metadata, &upload_marks)
        );
        assert!(
            failed_only
                .prepared()
                .matches(&failed_photo, &metadata, &upload_marks)
        );
        assert!(
            !failed_only
                .prepared()
                .matches(&sent_photo, &metadata, &upload_marks)
        );
    }
}
