use std::path::PathBuf;

use photorig_core::{ImageId, Orientation};
use photorig_meta::{FieldMode, MetadataTemplate, load_template};
use rune::{Tx, Waker};

use super::{BackgroundOpens, State, ViewMode};
use crate::metadata::{
    EditedPhotos, MarkEdit, Marks, MemoryStore, SaveFence, ScannedPhoto, StepId, TurnedFile,
};
use crate::sample;

impl State {
    pub(crate) fn show_sample_content(&mut self) {
        self.photos.mark_as_sample_content();
        let sample_fields = sample::metadata_fields();
        self.metadata = EditedPhotos::new(MemoryStore::with_unsaved_photos_holding(sample_fields));
        self.metadata_tools
            .use_active_template(Some(sample_template()));
    }

    pub(crate) fn read_metadata_from_files(&mut self) {
        let every_photo = (self.photos.records().iter())
            .map(|record| (record.id, record.path.clone()))
            .collect();
        self.read_metadata_from_files_of(every_photo);
    }

    pub(super) fn read_metadata_from_files_of(
        &mut self,
        photos_to_scan: Vec<(ImageId, PathBuf)>,
    ) -> SaveFence {
        let saves_flushed = self.metadata.fence_saves();
        let mut reread = self.metadata.starting_afresh_after(saves_flushed.clone());
        reread.continue_outside_history_of(&mut self.metadata);
        self.metadata = reread;
        self.ingest
            .read_joined_halves_with(|| self.metadata.join_reader());
        // Shift steps name photos by id, which the new listing gives to other photos.
        self.file_history.forget_capture_time_shifts();
        self.notices.dismiss_capture_time_undo_toast();
        self.stop_the_batch_waiting_for_opens_of_the_old_listing();
        let awaited: Vec<ImageId> = photos_to_scan.iter().map(|(photo, _)| *photo).collect();
        match self.photos.start_reading_marks(
            photos_to_scan,
            saves_flushed.clone(),
            self.metadata.unsaved(),
        ) {
            Ok(()) => self.metadata.expect_a_scan_of(awaited),
            Err(error) => eprintln!("metadata: {error}; marks show as photos are visited"),
        }
        saves_flushed
    }

    pub(crate) fn apply_metadata_settings(&mut self) {
        self.metadata_tools
            .load_code_files(self.settings.code_replacement_files.clone());
        self.reload_code_tables();
        let template = self.configured_template();
        self.metadata_tools.use_active_template(template);
    }

    fn configured_template(&mut self) -> Option<MetadataTemplate> {
        let Some(template_file) = self.metadata_tools.active_template_file.clone() else {
            return self.photos.shows_sample_content().then(sample_template);
        };
        match load_template(&template_file) {
            Ok(template) => Some(template),
            Err(error) => {
                self.notices.report_problem("Unreadable template", &error);
                None
            }
        }
    }

    pub(super) fn reload_code_tables(&mut self) {
        for error in self.metadata_tools.reload_code_tables() {
            self.notices
                .report_problem("Unreadable code replacements", &error);
        }
    }

    pub(crate) fn connect_metadata_waker(&mut self, waker: Waker) {
        self.photos.wake_mark_scan_through(&waker);
        self.photos.wake_shooting_info_through(waker.clone());
        self.photos.wake_preview_sizes_through(waker.clone());
        self.cropping.wake_reads_through(waker.clone());
        self.metadata.wake_through(waker);
    }

    pub(crate) fn apply_metadata_events(&mut self, transaction: &mut Tx) -> bool {
        self.log_newly_unsaved_metadata();
        let unsaved_changed = self.metadata.take_unsaved_news();
        let turned = self.metadata.take_turned_files();
        let turned_photos_shown = self.show_turned_files(turned);
        let scan_had_finished = self.photos.has_scanned_every_sidecar();
        let scanned = self.photos.take_scanned_marks();
        self.metadata.note_scanned(&scanned.read);
        let fields_read = self.metadata.take_background_reads();
        let shooting_info_read = self.photos.take_shooting_info_reads();
        let preview_sizes_read = self.read_preview_sizes_for_the_open_dialog();
        let crop_picture_read = self.take_crop_picture_reads();
        let crop_clipboard_read = self.take_crop_clipboard_reads(transaction);
        let opens = self.metadata.take_background_opens();
        let photos_opened = !opens.opened.is_empty();
        let captions_read = !scanned.read.is_empty() && self.browsing.filter().details.no_caption;
        let mut changed = unsaved_changed
            || turned_photos_shown
            || !scanned.found.is_empty()
            || captions_read
            || fields_read
            || shooting_info_read
            || preview_sizes_read
            || crop_picture_read
            || crop_clipboard_read
            || photos_opened
            || !opens.failures.is_empty();
        for failure in opens.failures {
            self.notices.report::<()>(Err(failure));
        }
        for photo in opens.opened {
            self.show_opened_photo(photo);
        }
        changed |= self.advance_the_batch_waiting_for_opens(&opens.arrived, transaction);
        let marks_arrived = !scanned.found.is_empty() || photos_opened;
        let saved_filter_asks_for_captions = !scanned.read.is_empty()
            && (self.settings.saved_filters.iter()).any(|saved| saved.details.no_caption);
        for found in scanned.found {
            self.show_scanned_photo(found);
        }
        let saved_filter_reads_fields = (self.settings.saved_filters.iter())
            .any(|saved| !saved.search_text.is_empty() || saved.details.no_caption);
        if marks_arrived
            || saved_filter_asks_for_captions
            || (fields_read && saved_filter_reads_fields)
        {
            self.photos.invalidate_counts();
        }
        let marks_changed = self.photos.counts_are_stale();
        if marks_changed {
            self.refresh_counts();
        }
        let hides_by_marks_or_text =
            self.browsing.filter().filters_marks() || self.browsing.filter().searches();
        let moves_by_marks = marks_changed && self.settings.general.sort.orders_by_marks();
        let text_arrived = fields_read
            && (self.browsing.filter().searches() || self.browsing.filter().details.no_caption);
        if (marks_arrived && hides_by_marks_or_text)
            || moves_by_marks
            || text_arrived
            || captions_read
        {
            self.reorder(transaction);
        }
        self.photos.finish_reading_marks(scan_had_finished);
        changed | self.show_caption_edits(transaction)
    }

    fn show_caption_edits(&mut self, transaction: &mut Tx) -> bool {
        if !self.metadata.take_caption_news() {
            return false;
        }
        match self.browsing.filter().details.no_caption {
            true => self.reorder(transaction),
            false => self.refresh_counts(),
        }
        true
    }

    pub(super) fn show_scanned_photo(&mut self, found: ScannedPhoto) {
        if self.metadata.is_open(found.photo) {
            return;
        }
        self.photos.adopt_crop(found.photo, found.crop);
        self.photos
            .show_marks_read_from_disk(found.photo, found.marks);
        self.metadata.note_scanned_fields(found.photo, found.fields);
    }

    pub(crate) fn save_before_closing(&mut self) {
        self.commit_open_field();
        self.metadata.wait_for_saves();
        self.remember_and_save_the_folder_views();
        self.wait_for_the_state_to_be_written();
        self.apply_state_write_reports();
        self.wait_for_the_settings_to_be_written();
        self.apply_settings_write_failures();
    }

    pub(crate) fn open_metadata(&mut self, index: usize) -> Option<ImageId> {
        if self.photos.placeholders().contains(index) {
            return None;
        }
        self.photos.read_shooting_info_of(index);
        self.open_fields_of(index)
    }

    pub(super) fn open_metadata_without_blocking(&mut self, index: usize) {
        if self.photos.placeholders().contains(index) {
            return;
        }
        match self.reads_in_the_background() {
            true => {
                self.photos.read_shooting_info_in_background_of(index);
                self.open_fields_in_background_of(index);
            }
            false => {
                self.open_metadata(index);
            }
        }
    }

    pub(super) fn read_shooting_info_without_blocking(&mut self, index: usize) {
        match self.reads_in_the_background() {
            true => self.photos.read_shooting_info_in_background_of(index),
            false => self.photos.read_shooting_info_of(index),
        }
    }

    pub(super) fn reads_in_the_background(&self) -> bool {
        !self.loader.decodes_inline() && !self.photos.shows_sample_content()
    }

    pub(super) fn open_fields_of(&mut self, index: usize) -> Option<ImageId> {
        if self.photos.placeholders().contains(index) {
            return None;
        }
        let record = self.photos.record(index)?;
        let photo = record.id;
        if self.metadata.is_open(photo) {
            return Some(photo);
        }
        let opened = self
            .metadata
            .open(photo, &record.path, record.companion_with_own_metadata());
        self.notices.report(opened)?;
        self.show_opened_photo(photo);
        Some(photo)
    }

    fn open_fields_in_background_of(&mut self, index: usize) {
        let Some(record) = self.photos.record(index) else {
            return;
        };
        let companion = record.companion_with_own_metadata();
        let started = self
            .metadata
            .open_in_background(record.id, &record.path, companion);
        self.notices.report(started);
    }

    // Pictures decoded from a turned file come out turned already, so they are decoded again.
    fn show_turned_files(&mut self, turned: Vec<TurnedFile>) -> bool {
        if turned.is_empty() {
            return false;
        }
        let listed = self.photos.indices_of_listed_photos_by_path();
        let turned: Vec<(usize, Orientation)> = turned
            .iter()
            .filter_map(|file| Some((*listed.get(file.path.as_path())?, file.orientation)))
            .collect();
        for (index, orientation) in turned {
            if self
                .photos
                .adopt_orientation_of_the_file(index, orientation)
            {
                self.decode_again(index);
            }
        }
        if self.browsing.view_mode() != ViewMode::Grid {
            self.load_loupe_window();
        }
        true
    }

    fn show_opened_photo(&mut self, photo: ImageId) {
        if let Some(marks) = self.metadata.marks(photo) {
            self.photos.show_marks_read_from_disk(photo, marks);
        }
        if let Some(stated) = self.metadata.crop(photo) {
            self.photos.adopt_crop(photo, stated);
        }
        self.show_in_inspector_once_opened(photo);
    }

    pub(super) fn save_marks_of(
        &mut self,
        indices: &[usize],
        edit_of: impl Fn(usize, Marks) -> MarkEdit,
    ) -> Option<StepId> {
        let marked = indices
            .iter()
            .filter_map(|&index| {
                let record = self.photos.record(index)?;
                Some((
                    record.id,
                    edit_of(index, self.photos.marks_shown_of(index)?),
                ))
            })
            .collect();
        let step = self.metadata.save_marks(marked);
        self.photos.adopt_marks_held_for(indices, &self.metadata);
        step
    }

    pub(crate) fn forget_metadata_of_the_open_folder(&mut self) {
        self.commit_open_field();
        self.background_opens = BackgroundOpens::default();
        self.cropping.clipboard.stop_pasting();
        self.inspector = Default::default();
        self.notices.clear_toast();
        self.histograms.forget_all();
    }
}

fn sample_template() -> MetadataTemplate {
    MetadataTemplate::from_fields(&sample::template_fields(), FieldMode::Replace)
}
