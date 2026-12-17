use std::path::PathBuf;

use photorig_core::ImageId;
use photorig_meta::{FieldMode, MetadataTemplate, load_template};
use rune::{Tx, Waker};

use super::State;
use crate::metadata::{
    CodeTables, EditedPhotos, FoldedGroup, MarkScan, Marks, MemoryStore, ScannedPhoto, SidecarStore,
};
use crate::sample;
use crate::shooting_info::read_shooting_info;
use crate::sidebar_layout;

impl State {
    pub(crate) fn show_sample_content(&mut self) {
        self.photos.shows_sample_content = true;
        let sample_fields = sample::metadata_fields();
        self.metadata = EditedPhotos::new(MemoryStore::with_unsaved_photos_holding(sample_fields));
        self.template = Some(sample_template());
    }

    pub(crate) fn read_metadata_from_files(&mut self) {
        let every_photo = (self.photos.records.iter())
            .map(|record| (record.id, record.path.clone()))
            .collect();
        self.read_metadata_from_files_of(every_photo);
    }

    pub(super) fn read_metadata_from_files_of(&mut self, photos_to_scan: Vec<(ImageId, PathBuf)>) {
        let mut reread = EditedPhotos::new(SidecarStore::new());
        reread.continue_outside_history_of(&mut self.metadata);
        self.metadata = reread;
        self.photos.mark_scan = None;
        self.photos.marks_loaded = photos_to_scan.is_empty();
        if self.photos.marks_loaded {
            return;
        }
        match MarkScan::of(photos_to_scan) {
            Ok(scan) => self.photos.mark_scan = Some(scan),
            Err(error) => {
                eprintln!("metadata: {error}; marks show as photos are visited");
                self.photos.marks_loaded = true;
            }
        }
    }

    pub(crate) fn apply_metadata_settings(&mut self) {
        self.codes = CodeTables::from_files(self.settings.code_replacement_files.clone());
        self.reload_code_tables();
        self.template = self.configured_template();
    }

    fn configured_template(&mut self) -> Option<MetadataTemplate> {
        let Some(template_file) = self.settings.metadata_template.clone() else {
            return self.photos.shows_sample_content.then(sample_template);
        };
        match load_template(&template_file) {
            Ok(template) => Some(template),
            Err(error) => {
                self.report_problem("Unreadable template", &error);
                None
            }
        }
    }

    pub(super) fn reload_code_tables(&mut self) {
        for error in self.codes.reload_if_changed() {
            self.report_problem("Unreadable code replacements", &error);
        }
    }

    pub(crate) fn connect_metadata_waker(&mut self, waker: Waker) {
        if let Some(scan) = &self.photos.mark_scan {
            scan.wake_through(waker.clone());
        }
        self.metadata.wake_through(waker);
    }

    pub(crate) fn apply_metadata_events(&mut self, transaction: &mut Tx) -> bool {
        let failures = self.metadata.take_save_failures();
        let scan_had_finished = self.has_scanned_every_sidecar();
        let scanned = self
            .photos
            .mark_scan
            .as_ref()
            .map(MarkScan::take_found)
            .unwrap_or_default();
        let fields_read = self.metadata.take_background_reads();
        let changed = !failures.is_empty() || !scanned.is_empty() || fields_read;
        for failure in failures {
            self.report::<()>(Err(failure));
        }
        let marks_arrived = !scanned.is_empty();
        for found in scanned {
            self.show_scanned_photo(found);
        }
        let saved_filter_searches = self
            .settings
            .saved_filters
            .iter()
            .any(|saved| !saved.search_text.is_empty());
        if marks_arrived || (fields_read && saved_filter_searches) {
            self.photos.counts_stale = true;
        }
        let marks_changed = self.photos.counts_stale;
        if marks_changed {
            self.refresh_counts();
        }
        let hides_by_marks_or_text = self.filter.filters_marks() || self.filter.searches();
        let moves_by_marks = marks_changed && self.settings.general.sort.orders_by_marks();
        let text_arrived = fields_read && self.filter.searches();
        if (marks_arrived && hides_by_marks_or_text) || moves_by_marks || text_arrived {
            self.reorder(transaction);
        }
        self.photos.marks_loaded |= scan_had_finished;
        changed
    }

    pub(super) fn has_scanned_every_sidecar(&self) -> bool {
        (self.photos.mark_scan.as_ref()).is_some_and(MarkScan::has_found_everything)
    }

    pub(super) fn show_scanned_photo(&mut self, found: ScannedPhoto) {
        if let Some(crop) = found.crop {
            self.photos.crops.insert(found.photo, crop);
        }
        if self.metadata.is_open(found.photo) {
            return;
        }
        self.show_marks_read_from_disk(found.photo, found.marks);
        self.metadata.note_scanned_fields(found.photo, found.fields);
    }

    pub(crate) fn save_before_closing(&mut self) {
        self.commit_open_field();
        self.metadata.wait_for_saves();
        self.remember_and_save_the_folder_views();
    }

    pub(crate) fn open_metadata(&mut self, index: usize) -> Option<ImageId> {
        if self.photos.placeholders.contains(index) {
            return None;
        }
        self.read_shooting_info_of(index);
        self.open_fields_of(index)
    }

    pub(super) fn open_fields_of(&mut self, index: usize) -> Option<ImageId> {
        if self.photos.placeholders.contains(index) {
            return None;
        }
        let record = self.photos.records.get(index)?;
        let photo = record.id;
        if self.metadata.is_open(photo) {
            return Some(photo);
        }
        let opened = self
            .metadata
            .open(photo, &record.path, record.companion.as_deref());
        self.report(opened)?;
        if let Some(marks) = self.metadata.marks(photo) {
            self.show_marks_read_from_disk(photo, marks);
        }
        Some(photo)
    }

    pub(super) fn marks_shown_of(&self, index: usize) -> Option<Marks> {
        let record = self.photos.records.get(index)?;
        Some(Marks {
            rating: record.rating,
            label: record.label,
            tagged: record.tagged,
            orientation: self.photos.orientations.get(&index).copied(),
        })
    }

    pub(super) fn save_marks_of(&mut self, indices: &[usize]) {
        let marked = indices
            .iter()
            .filter_map(|&index| {
                let record = self.photos.records.get(index)?;
                Some((record.id, self.marks_shown_of(index)?))
            })
            .collect();
        self.metadata.save_marks(marked);
    }

    pub(crate) fn forget_metadata_of_the_open_folder(&mut self) {
        self.save_before_closing();
        self.inspector = Default::default();
        self.toast = None;
        self.photos.shooting_info.clear();
        self.histograms.clear();
    }

    pub(crate) fn use_sidebar_layout_file(&mut self, file: PathBuf) {
        self.sidebar_layout = sidebar_layout::load_or_default(&file);
        self.sidebar_layout_file = Some(file);
    }

    pub(crate) fn toggle_group(&mut self, group: FoldedGroup) {
        let open_groups = &mut self.sidebar_layout.open_groups;
        if !open_groups.remove(&group) {
            open_groups.insert(group);
        }
        self.save_sidebar_layout();
    }

    fn save_sidebar_layout(&self) {
        let Some(file) = &self.sidebar_layout_file else {
            return;
        };
        if let Err(error) = sidebar_layout::save(file, &self.sidebar_layout) {
            eprintln!("sidebar layout: {}: {error}", file.display());
        }
    }

    fn show_marks_read_from_disk(&mut self, photo: ImageId, marks: Marks) {
        let at_its_ingest_position = self.photos.records.get_mut(photo.0 as usize);
        let Some(record) = at_its_ingest_position.filter(|record| record.id == photo) else {
            return;
        };
        if let Some(orientation) = marks.orientation {
            self.photos
                .orientations
                .entry(photo.0 as usize)
                .or_insert(orientation);
        }
        let unmarked = !record.tagged && record.label.is_none() && record.rating.0 == 0;
        if unmarked {
            record.rating = marks.rating;
            record.label = marks.label;
            record.tagged = marks.tagged;
            self.photos.counts_stale = true;
        }
    }

    pub(super) fn read_shooting_info_of(&mut self, index: usize) {
        let Some(record) = self.photos.records.get_mut(index) else {
            return;
        };
        let shows_sample_content = self.photos.shows_sample_content;
        self.photos
            .shooting_info
            .entry(record.id)
            .or_insert_with(|| match shows_sample_content {
                true => sample::shooting_info(),
                false => read_shooting_info(record),
            });
    }
}

fn sample_template() -> MetadataTemplate {
    MetadataTemplate::from_fields(&sample::template_fields(), FieldMode::Replace)
}
