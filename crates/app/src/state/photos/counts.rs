use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use photorig_core::{ImageRecord, is_video_path};

use super::{Photos, Placeholders};
use crate::metadata::EditedPhotos;
use crate::saved_filters::SavedFilter;
use crate::state::mark_filter::{LabelOption, STAR_OPTIONS, rating_position};
use crate::state::{Filter, PreparedFilter, UploadMarks};
use crate::view_text::counted_noun;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct LibraryCounts {
    holds_video: bool,
    pub(crate) in_scope: usize,
    pub(crate) tagged_in_scope: usize,
    pub(crate) by_stars: [usize; STAR_OPTIONS],
    pub(crate) by_label: [usize; LabelOption::ALL.len()],
    pub(crate) tagged: usize,
    pub(crate) by_camera: BTreeMap<String, usize>,
    pub(crate) by_lens: BTreeMap<String, usize>,
    first_day_shot: Option<NaiveDate>,
    shot_on_several_days: bool,
    pub(crate) by_saved_filter: Vec<usize>,
    pub(crate) by_folder: HashMap<PathBuf, usize>,
}

impl LibraryCounts {
    fn of(
        records: &[ImageRecord],
        placeholders: &Placeholders,
        filter: &Filter,
        metadata: &EditedPhotos,
        upload_marks: &UploadMarks,
        saved_filters: &[SavedFilter],
    ) -> Self {
        let saved_as_filters: Vec<Filter> =
            saved_filters.iter().map(SavedFilter::to_filter).collect();
        let compiled_saved: Vec<PreparedFilter> =
            saved_as_filters.iter().map(Filter::prepared).collect();
        let filter = filter.prepared();
        let mut counts = Self {
            by_saved_filter: vec![0; compiled_saved.len()],
            ..Self::default()
        };
        for (index, record) in records.iter().enumerate() {
            if !placeholders.is_withdrawn(index) {
                counts.holds_video |= is_video_path(&record.path);
                counts.tagged += usize::from(record.tagged);
                if let Some(model) = &record.camera.model {
                    count_name(&mut counts.by_camera, model);
                }
                if let Some(lens) = &record.shooting.lens {
                    count_name(&mut counts.by_lens, lens);
                }
                if let Some(taken) = record.capture_time {
                    counts.note_day_shot(taken.date());
                }
                for (slot, saved) in counts.by_saved_filter.iter_mut().zip(&compiled_saved) {
                    if saved.matches(record, metadata, upload_marks) {
                        *slot += 1;
                    }
                }
                if filter.is_in_scope(record, metadata, upload_marks) {
                    counts.in_scope += 1;
                    counts.tagged_in_scope += usize::from(record.tagged);
                    counts.by_stars[rating_position(record.rating)] += 1;
                    counts.by_label[LabelOption::of(record.label).position()] += 1;
                }
            }
        }
        counts
    }
}

impl LibraryCounts {
    pub(crate) fn noun(&self) -> &'static str {
        counted_noun(self.holds_video)
    }

    pub(crate) fn photos_in_folder(&self, folder: &Path) -> usize {
        self.by_folder.get(folder).copied().unwrap_or_default()
    }

    fn count_by_folder(mut self, records: &[ImageRecord], placeholders: &Placeholders) -> Self {
        for (index, record) in records.iter().enumerate() {
            let Some(folder) = record.path.parent() else {
                continue;
            };
            if placeholders.contains(index) {
                continue;
            }
            match self.by_folder.get_mut(folder) {
                Some(count) => *count += 1,
                None => {
                    self.by_folder.insert(folder.to_owned(), 1);
                }
            }
        }
        self
    }

    pub(crate) fn untagged_in_scope(&self) -> usize {
        self.in_scope - self.tagged_in_scope
    }

    pub(crate) fn shot_on_several_days(&self) -> bool {
        self.shot_on_several_days
    }

    fn note_day_shot(&mut self, day: NaiveDate) {
        let first_day = *self.first_day_shot.get_or_insert(day);
        self.shot_on_several_days |= day != first_day;
    }
}

fn count_name(counts: &mut BTreeMap<String, usize>, name: &str) {
    match counts.get_mut(name) {
        Some(count) => *count += 1,
        None => {
            counts.insert(name.to_owned(), 1);
        }
    }
}

impl Photos {
    pub(crate) fn counts(&self) -> &LibraryCounts {
        &self.counts
    }

    // The files count too: the last video may have left the listing before its message is made.
    pub(in crate::state) fn noun_for<'a>(
        &self,
        files: impl IntoIterator<Item = &'a Path>,
    ) -> &'static str {
        match files.into_iter().any(is_video_path) {
            true => counted_noun(true),
            false => self.counts.noun(),
        }
    }

    pub(crate) fn counts_as_listed_now(
        &self,
        filter: &Filter,
        metadata: &EditedPhotos,
        upload_marks: &UploadMarks,
        saved_filters: &[SavedFilter],
    ) -> LibraryCounts {
        LibraryCounts::of(
            &self.records,
            &self.placeholders,
            filter,
            metadata,
            upload_marks,
            saved_filters,
        )
    }

    pub(in crate::state) fn recount(
        &mut self,
        filter: &Filter,
        metadata: &EditedPhotos,
        upload_marks: &UploadMarks,
        saved_filters: &[SavedFilter],
        by_folder: bool,
    ) {
        let counts = self.counts_as_listed_now(filter, metadata, upload_marks, saved_filters);
        self.counts = match by_folder {
            true => counts.count_by_folder(&self.records, &self.placeholders),
            false => counts,
        };
        self.counts_stale = false;
    }

    pub(in crate::state) fn invalidate_counts(&mut self) {
        self.counts_stale = true;
    }

    pub(in crate::state) fn counts_are_stale(&self) -> bool {
        self.counts_stale
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::Rating;

    use super::*;
    use crate::metadata::MemoryStore;
    use crate::state::Placeholder;
    use crate::state::tests::record_named;

    #[test]
    fn counts_what_the_filter_scope_shows_and_every_camera() {
        let mut tagged_d5 = record_named("a.NEF");
        tagged_d5.tagged = true;
        tagged_d5.camera.model = Some("NIKON D5".into());
        let mut rated_z6 = record_named("b.NEF");
        rated_z6.rating = Rating::new(4).unwrap();
        rated_z6.camera.model = Some("NIKON Z 6".into());
        let mut rejected_d5 = record_named("d.NEF");
        rejected_d5.rating = Rating::REJECTED;
        rejected_d5.camera.model = Some("NIKON D5".into());
        let records = [tagged_d5, rated_z6, record_named("c.NEF"), rejected_d5];
        let only_d5 = Filter {
            camera: Some("NIKON D5".into()),
            ..Filter::default()
        };
        let saved = [SavedFilter::from_filter("D5".to_owned(), &only_d5)];

        let counts = LibraryCounts::of(
            &records,
            &Placeholders::default(),
            &only_d5,
            &EditedPhotos::new(MemoryStore::default()),
            &UploadMarks::default(),
            &saved,
        );

        assert_eq!((counts.in_scope, counts.tagged_in_scope), (2, 1));
        assert_eq!(counts.untagged_in_scope(), 1);
        assert_eq!(counts.by_stars, [1, 1, 0, 0, 0, 0, 0]);
        assert_eq!(counts.by_label[LabelOption::NoLabel.position()], 2);
        assert_eq!(counts.tagged, 1);
        assert_eq!(counts.by_camera["NIKON D5"], 2);
        assert_eq!(counts.by_camera["NIKON Z 6"], 1);
        assert_eq!(counts.by_saved_filter, [2]);
    }

    #[test]
    fn photos_withdrawn_from_disk_count_toward_no_camera_and_no_tag() {
        let mut gone = record_named("a.NEF");
        gone.tagged = true;
        gone.camera.model = Some("NIKON D5".into());
        let mut kept = record_named("b.NEF");
        kept.camera.model = Some("NIKON Z 6".into());
        let mut placeholders = Placeholders::default();
        placeholders.set(0, Placeholder::Withdrawn);

        let counts = LibraryCounts::of(
            &[gone, kept],
            &placeholders,
            &Filter::default(),
            &EditedPhotos::new(MemoryStore::default()),
            &UploadMarks::default(),
            &[],
        );

        assert_eq!(counts.tagged, 0);
        assert_eq!(counts.by_camera.keys().collect::<Vec<_>>(), ["NIKON Z 6"]);
    }
}
