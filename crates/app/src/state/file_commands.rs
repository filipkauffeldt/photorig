use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_core::ImageRecord;
use photorig_meta::expand_hot_codes_then_variables;
use rune::{TextEdit, TrashError, Tx};

use super::background_file_operations::FileOperationReport;
use super::file_history::FileUndoStep;
use super::file_operation::FileOperation;
use super::{
    BatchJobHandle, DialogPlace, HoldingWork, JobProgress, Overlay, Photos, RenameWindow, State,
    ViewMode,
};
use crate::file_ops::{
    self, BatchOutcome, MovedFile, PhotoFiles, PlacedPhoto, RenamePlan, base_name_of,
};
use crate::library::{self, Item};
use crate::loader::Loader;
use crate::metadata::{OutsideStep, expansion_context};
use crate::state::Selection;
use crate::view_text::counted;

const PREVIEWED_RENAMES: usize = 6;

impl State {
    pub(crate) fn open_delete_confirmation(&mut self) -> bool {
        if self.browsing.action_targets().is_empty() {
            return false;
        }
        self.commit_open_field();
        self.overlay.top = super::Overlay::ConfirmDelete;
        true
    }

    pub(crate) fn confirm_delete(&mut self, transaction: &mut Tx) {
        self.close_overlay();
        let targets = self.action_target_records();
        if targets.is_empty() || self.refuse_while_photos_are_held() {
            return;
        }
        self.save_open_field_and_wait_for_metadata();
        let photos: Vec<PhotoFiles> = targets.iter().map(file_ops::photo_files_of).collect();
        let files: Vec<PathBuf> = (photos.iter())
            .flat_map(|photo| photo.files.iter().cloned())
            .collect();
        let folders_when_asked = self.folder.members.clone();
        let noun = self
            .photos
            .noun_for(photos.iter().map(|photo| photo.photo.as_path()));
        let job = self.start_delete_job(photos.len(), noun);
        self.hold_photos(HoldingWork::Delete, job.id(), files.clone());
        let queued = transaction.trash_paths(
            files,
            move |state: &mut State, outcome, transaction: &mut Tx| {
                state.report_trashed_photos(&photos, &folders_when_asked, &outcome, transaction);
                job.finish();
                state.resume_what_waited_for_the_photos(transaction);
            },
        );
        if let Err(error) = queued {
            self.release_photos(&[], Vec::new());
            self.notices.report_problem("Cannot delete", &error);
        }
    }

    fn start_delete_job(&mut self, photo_count: usize, noun: &str) -> BatchJobHandle {
        let label = format!("Deleting {}", counted(photo_count, noun));
        self.batch_jobs
            .start(label, JobProgress::Indeterminate, false)
    }

    fn report_trashed_photos(
        &mut self,
        photos: &[PhotoFiles],
        folders_when_asked: &[PathBuf],
        outcome: &Result<(), TrashError>,
        transaction: &mut Tx,
    ) {
        let gone_files = file_ops::trashed_files(photos, outcome);
        self.release_photos(&[], gone_files.into_iter().map(Path::to_owned).collect());
        let failures = file_ops::failed_deletions(photos, outcome);
        let deleted = photos.len() - failures.len();
        let noun = self
            .photos
            .noun_for(photos.iter().map(|photo| photo.photo.as_path()));
        if file_ops::any_file_trashed(outcome) && self.folder.members == folders_when_asked {
            self.withdraw_trashed_photos(photos, outcome, transaction);
        }
        if deleted > 0 {
            self.notices
                .show_notice(format!("Deleted {}", counted(deleted, noun)));
        }
        for failure in failures {
            self.notices.report_problem("Cannot delete", &failure);
        }
    }

    fn withdraw_trashed_photos(
        &mut self,
        photos: &[PhotoFiles],
        outcome: &Result<(), TrashError>,
        transaction: &mut Tx,
    ) {
        let trashed = file_ops::trashed_files(photos, outcome);
        let (gone, kept): (Vec<&Path>, Vec<&Path>) = (photos.iter())
            .map(|photo| photo.photo.as_path())
            .partition(|photo| trashed.contains(photo));
        for index in self.photos.indices_of_listed_paths(kept) {
            self.forget_trashed_companions(index, &trashed);
        }
        let leaving = self.photos.indices_of_listed_paths(gone);
        self.withdraw_photos_at(&leaving, transaction);
    }

    fn forget_trashed_companions(&mut self, index: usize, trashed: &HashSet<&Path>) {
        if let Some(record) = self.photos.without_trashed_companions(index, trashed) {
            self.loader.replace(index, item_of(record));
        }
    }

    pub(crate) fn open_rename(&mut self) -> bool {
        let targets = self.browsing.action_targets();
        let Some(seed) = rename_seed(&self.photos, &targets) else {
            return false;
        };
        self.commit_open_field();
        self.reload_code_tables();
        self.overlay.top = Overlay::Rename(Box::new(RenameWindow::seeded(&seed)));
        true
    }

    pub(crate) fn rename_template_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay.top {
            Overlay::Rename(window) => Some(&mut window.template),
            _ => None,
        }
    }

    pub(crate) fn rename_target_count(&self) -> usize {
        self.browsing.action_targets().len()
    }

    pub(crate) fn rename_edits_one_photo(&self) -> bool {
        self.browsing.action_targets().len() == 1
    }

    pub(crate) fn rename_preview(&self) -> Vec<(String, String)> {
        self.browsing
            .action_targets()
            .into_iter()
            .take(PREVIEWED_RENAMES)
            .enumerate()
            .filter_map(|(position, index)| {
                let record = self.photos.record(index)?;
                let base = self.expanded_rename_base(record, position)?;
                let new_name = library::file_name(&file_ops::with_base(&record.path, &base));
                Some((library::file_name(&record.path), new_name))
            })
            .collect()
    }

    pub(crate) fn apply_rename(&mut self) {
        if self.browsing.action_targets().is_empty() {
            self.close_overlay();
            return;
        }
        self.save_open_field_and_wait_for_metadata();
        let plans = self.planned_renames();
        self.close_overlay();
        if plans.is_empty() || self.refuse_while_photos_are_held() {
            return;
        }
        let folders_when_asked = self.folder.members.clone();
        let noun = self
            .photos
            .noun_for(plans.iter().map(|plan| plan.record.path.as_path()));
        let label = format!("Renaming {}", counted(plans.len(), noun));
        let moved_files = plans
            .iter()
            .map(|plan| files_holding_metadata(&plan.record));
        self.start_file_operation(
            FileOperation::Rename,
            label,
            plans.len(),
            moved_files.collect(),
            move |before_each_photo| {
                let outcome = file_ops::rename_photos(&plans, before_each_photo);
                FileOperationReport::Renamed {
                    folders_when_asked,
                    outcome,
                }
            },
        );
    }

    fn planned_renames(&self) -> Vec<RenamePlan> {
        self.browsing
            .action_targets()
            .into_iter()
            .enumerate()
            .filter_map(|(position, index)| {
                let record = self.photos.record(index)?;
                let new_base = self.expanded_rename_base(record, position)?;
                Some(RenamePlan {
                    record: record.clone(),
                    new_base,
                })
            })
            .collect()
    }

    pub(super) fn report_renamed(
        &mut self,
        folders_when_asked: &[PathBuf],
        outcome: BatchOutcome,
        transaction: &mut Tx,
    ) {
        let moves = [outcome.moves(), outcome.stranded()].concat();
        self.release_photos(&moves, Vec::new());
        if !outcome.placed.is_empty() {
            self.remember_file_undo(FileUndoStep {
                photos: outcome.placed.clone(),
                left_the_folder: false,
            });
        }
        if !moves.is_empty() && self.folder.members == folders_when_asked {
            self.refresh_order(transaction);
        }
        self.show_operation_result(FileOperation::Rename, &outcome);
        self.report_failures(FileOperation::Rename, outcome.failures);
    }

    fn expanded_rename_base(&self, record: &ImageRecord, position: usize) -> Option<String> {
        let Overlay::Rename(window) = &self.overlay.top else {
            return None;
        };
        let template = window.template.text.clone();
        let fields = self.metadata.fields(record.id).cloned().unwrap_or_default();
        let mut context = expansion_context(record, &fields);
        context.sequence = Some(position as u64 + 1);
        let codes = self.metadata_tools.codes().set();
        let base = expand_hot_codes_then_variables(&template, &context, codes);
        (!base.trim().is_empty()).then_some(base)
    }

    pub(super) fn adopt_renamed_paths(&mut self, index: usize, renames: &HashMap<&Path, &Path>) {
        if let Some(record) = self.photos.rename_files(index, renames) {
            let companion = record.companion_with_own_metadata();
            self.metadata
                .follow_rename(record.id, &record.path, companion);
            self.loader.replace(index, item_of(record));
            if self.loader.is_unreadable(index) {
                self.retry_thumbnail(index);
            }
        }
    }

    pub(crate) fn choose_destination_for_copy(&mut self, transaction: &mut Tx) {
        self.choose_destination(false, transaction);
    }

    pub(crate) fn choose_destination_for_move(&mut self, transaction: &mut Tx) {
        self.choose_destination(true, transaction);
    }

    fn choose_destination(&mut self, moving: bool, transaction: &mut Tx) {
        let title = match moving {
            true => "Move to folder",
            false => "Copy to folder",
        };
        self.ask_for_folder(
            DialogPlace::Folders,
            title,
            transaction,
            move |state, destination, _| match moving {
                true => state.move_selection_to(&destination),
                false => state.copy_selection_to(&destination),
            },
        );
    }

    pub(crate) fn copy_selection_to(&mut self, destination: &Path) {
        let targets = self.action_target_records();
        if targets.is_empty() || self.refuse_while_photos_are_held() {
            return;
        }
        self.commit_open_field();
        let check = self.metadata.retry_unsaved_then_check();
        let destination = destination.to_owned();
        let label = format!("Copying to {}", library::file_name(&destination));
        self.start_file_operation(
            FileOperation::Copy,
            label,
            targets.len(),
            Vec::new(),
            move |before_each_photo| {
                let outcome = file_ops::copy_photos(
                    &targets,
                    &destination,
                    |photo| check.refuse_unsaved(photo),
                    before_each_photo,
                );
                FileOperationReport::Copied {
                    destination,
                    outcome,
                }
            },
        );
    }

    pub(super) fn report_copied(
        &mut self,
        destination: &Path,
        outcome: BatchOutcome,
        transaction: &mut Tx,
    ) {
        self.release_photos(&[], Vec::new());
        if !outcome.placed.is_empty() && self.folder.holds(destination) {
            self.reload_folder_keeping_view(transaction);
        }
        self.show_operation_result(FileOperation::Copy, &outcome);
        self.report_failures(FileOperation::Copy, outcome.failures);
    }

    pub(crate) fn move_selection_to(&mut self, destination: &Path) {
        let targets: Vec<ImageRecord> = (self.action_target_records().into_iter())
            .filter(|record| !is_in_folder(record, destination))
            .collect();
        if targets.is_empty() {
            self.notices.show_notice("Already in this folder".into());
            return;
        }
        if self.refuse_while_photos_are_held() {
            return;
        }
        self.save_open_field_and_wait_for_metadata();
        let folders_when_asked = self.folder.members.clone();
        let destination = destination.to_owned();
        let label = format!("Moving to {}", library::file_name(&destination));
        let moved_files = targets.iter().map(files_holding_metadata);
        self.start_file_operation(
            FileOperation::Move,
            label,
            targets.len(),
            moved_files.collect(),
            move |before_each_photo| {
                let outcome = file_ops::move_photos(&targets, &destination, before_each_photo);
                FileOperationReport::Moved {
                    destination,
                    folders_when_asked,
                    outcome,
                }
            },
        );
    }

    pub(super) fn report_moved(
        &mut self,
        destination: &Path,
        folders_when_asked: &[PathBuf],
        outcome: BatchOutcome,
        transaction: &mut Tx,
    ) {
        let moves = [outcome.moves(), outcome.stranded()].concat();
        self.release_photos(&moves, Vec::new());
        if !outcome.placed.is_empty() {
            self.remember_file_undo(FileUndoStep {
                photos: outcome.placed.clone(),
                left_the_folder: true,
            });
            self.show_moved_photos(destination, folders_when_asked, &outcome, transaction);
        }
        self.show_operation_result(FileOperation::Move, &outcome);
        self.report_failures(FileOperation::Move, outcome.failures);
    }

    fn show_moved_photos(
        &mut self,
        destination: &Path,
        folders_when_asked: &[PathBuf],
        outcome: &BatchOutcome,
        transaction: &mut Tx,
    ) {
        let asked_from_these_folders = self.folder.members == folders_when_asked;
        match (self.folder.holds(destination), asked_from_these_folders) {
            (true, _) => self.reload_folder_keeping_view(transaction),
            (false, true) => {
                let moved = outcome
                    .placed
                    .iter()
                    .filter_map(path_the_photo_was_moved_to);
                let leaving = self.photos.indices_of_listed_paths(moved);
                self.withdraw_photos_at(&leaving, transaction);
            }
            (false, false) => {}
        }
    }

    fn show_operation_result(&mut self, operation: FileOperation, outcome: &BatchOutcome) {
        let photos = outcome.placed.len();
        if photos == 0 && !outcome.cancelled {
            return;
        }
        let noun = self
            .photos
            .noun_for(outcome.placed.iter().map(|placed| placed.photo.as_path()));
        let message = operation.result_message(photos, noun, outcome.cancelled);
        match operation.can_be_undone() && photos > 0 {
            true => self.notices.show_file_undo_toast(message),
            false => self.notices.show_notice(message),
        }
    }

    fn report_failures(&mut self, operation: FileOperation, failures: Vec<file_ops::FileOpError>) {
        for failure in failures {
            self.notices
                .report_problem(operation.failure_summary(), &failure);
        }
    }

    fn action_target_records(&self) -> Vec<ImageRecord> {
        (self.browsing.action_targets().into_iter())
            .filter_map(|index| self.photos.record(index).cloned())
            .collect()
    }

    pub(crate) fn undo_latest_file_operation(&mut self) -> bool {
        if self.refuse_while_photos_are_held() {
            return false;
        }
        let Some(step) = self.file_history.take_latest_file_undo() else {
            return false;
        };
        self.notices.dismiss_undo_toast();
        self.save_open_field_and_wait_for_metadata();
        let folders_when_asked = self.folder.members.clone();
        let noun = self
            .photos
            .noun_for(step.photos.iter().map(|photo| photo.photo.as_path()));
        let label = format!("Undoing {}", counted(step.photos.len(), noun));
        let photo_count = step.photos.len();
        let kept_in_case_the_worker_cannot_start = step.clone();
        let moved_files = (step.photos.iter().rev())
            .map(|placed| placed.files.iter().map(|moved| moved.to.clone()).collect())
            .collect();
        let started = self.start_file_operation(
            FileOperation::Undo,
            label,
            photo_count,
            moved_files,
            move |before_each_photo| {
                let outcome = file_ops::undo_photos(&step.photos, before_each_photo);
                FileOperationReport::Undone {
                    step,
                    folders_when_asked,
                    outcome,
                }
            },
        );
        if !started {
            self.file_history
                .restore_file_undo(kept_in_case_the_worker_cannot_start);
        }
        started
    }

    pub(super) fn report_undone(
        &mut self,
        step: FileUndoStep,
        folders_when_asked: &[PathBuf],
        outcome: BatchOutcome,
        transaction: &mut Tx,
    ) {
        let mut moves = reversed_moves(&outcome.moves());
        moves.extend(outcome.stranded());
        self.release_photos(&moves, Vec::new());
        if !moves.is_empty() {
            self.show_undone_photos(&step, folders_when_asked, &outcome, transaction);
        }
        let still_to_undo = step
            .without_photos_undone_in(&outcome.placed)
            .without_files_put_back(&outcome.stranded());
        match still_to_undo.photos.is_empty() {
            true => self
                .metadata
                .forget_latest_outside(OutsideStep::FileOperation),
            false => self.file_history.restore_file_undo(still_to_undo),
        }
        self.show_operation_result(FileOperation::Undo, &outcome);
        self.report_failures(FileOperation::Undo, outcome.failures);
    }

    fn show_undone_photos(
        &mut self,
        step: &FileUndoStep,
        folders_when_asked: &[PathBuf],
        outcome: &BatchOutcome,
        transaction: &mut Tx,
    ) {
        match step.left_the_folder {
            true => self.show_photos_moved_back(&outcome.placed, transaction),
            false if self.folder.members == folders_when_asked => self.refresh_order(transaction),
            false => {}
        }
    }

    fn show_photos_moved_back(&mut self, undone: &[PlacedPhoto], transaction: &mut Tx) {
        let came_back_to_an_open_folder = undone
            .iter()
            .flat_map(|placed| &placed.files)
            .filter_map(|moved| moved.from.parent())
            .any(|folder| self.folder.holds(folder));
        match came_back_to_an_open_folder {
            true => self.reload_folder_keeping_view(transaction),
            false => {
                let moved_away = undone.iter().map(|placed| placed.photo.as_path());
                let leaving = self.photos.indices_of_listed_paths(moved_away);
                self.withdraw_photos_at(&leaving, transaction);
            }
        }
    }

    fn remember_file_undo(&mut self, step: FileUndoStep) {
        self.file_history.remember_file_undo(step);
        self.metadata.record_outside(OutsideStep::FileOperation);
    }

    fn save_open_field_and_wait_for_metadata(&mut self) {
        self.commit_open_field();
        self.metadata.wait_for_saves();
    }

    fn reload_folder_keeping_view(&mut self, transaction: &mut Tx) {
        if self.folder.members.is_empty() {
            return;
        }
        self.commit_open_field();
        let scroll = self.browsing.grid().scroll_offset();
        let selected_paths: Vec<PathBuf> = self
            .browsing
            .action_targets()
            .into_iter()
            .filter_map(|index| self.photos.record(index))
            .map(|record| record.path.clone())
            .collect();
        let cursor_path = self
            .photos
            .record(self.browsing.cursor())
            .map(|record| record.path.clone());
        let listing = match library::items_in_folders(&self.folder.members) {
            Ok(listing) => listing,
            Err(error) => {
                self.notices.report_problem("Cannot re-read folder", &error);
                return;
            }
        };
        let items: Arc<[Item]> = listing.items.into();
        self.folder.files_not_shown = listing.files_not_shown;
        let loader = Loader::new(items.clone(), self.loader.decodes_inline());
        if let Some(waker) = &self.waker {
            loader.set_waker(waker.clone());
        }
        self.loader = Arc::new(loader);
        self.photos.relist(&items);
        self.forget_histograms_keyed_by_old_photo_ids();
        self.thumbnails = Default::default();
        self.loupe.images.clear();
        self.ingest.unbind_arrivals();
        self.read_metadata_from_files();
        if let Some(waker) = self.waker.clone() {
            self.connect_metadata_waker(waker);
        }
        self.apply_metadata_settings();
        self.restore_view_after_reload(selected_paths, cursor_path, scroll, transaction);
    }

    fn forget_histograms_keyed_by_old_photo_ids(&mut self) {
        self.histograms = Default::default();
    }

    fn restore_view_after_reload(
        &mut self,
        selected_paths: Vec<PathBuf>,
        cursor_path: Option<PathBuf>,
        scroll: f32,
        transaction: &mut Tx,
    ) {
        let index_of_path = self.photos.indices_of_listed_photos_by_path();
        let selected: Vec<usize> = selected_paths
            .iter()
            .filter_map(|path| index_of_path.get(path.as_path()).copied())
            .collect();
        let cursor = cursor_path
            .as_deref()
            .and_then(|path| index_of_path.get(path).copied())
            .or_else(|| selected.first().copied())
            .unwrap_or(0);
        let mut selection = Selection::default();
        selection.select_each(selected);
        if selection.is_empty() && cursor < self.photos.image_count() {
            selection = Selection::only(cursor);
        }
        self.save_open_field_and_adopt(cursor, selection);
        self.show_current_photo_in_inspector();
        self.refresh_order(transaction);
        if self.browsing.view_mode() == ViewMode::Grid {
            self.browsing.scroll_grid_to(scroll);
            transaction.scroll_to_instant("grid", 0.0, scroll);
            self.reveal_cursor_in_grid(transaction);
        }
    }
}

fn files_holding_metadata(record: &ImageRecord) -> Vec<PathBuf> {
    std::iter::once(record.path.clone())
        .chain(record.companion_with_own_metadata().map(Path::to_owned))
        .collect()
}

fn is_in_folder(record: &ImageRecord, folder: &Path) -> bool {
    (record.path.parent()).is_some_and(|parent| crate::folder_identity::same_folder(parent, folder))
}

fn path_the_photo_was_moved_to(placed: &PlacedPhoto) -> Option<&Path> {
    (placed.files.iter())
        .find(|moved| moved.from == placed.photo)
        .map(|moved| moved.to.as_path())
}

fn reversed_moves(moves: &[MovedFile]) -> Vec<MovedFile> {
    moves
        .iter()
        .map(|one| MovedFile {
            from: one.to.clone(),
            to: one.from.clone(),
        })
        .collect()
}

fn item_of(record: &ImageRecord) -> Item {
    Item::File {
        path: record.path.clone(),
        companion: record.companion.clone(),
        voice_memo: record.voice_memo.clone(),
    }
}

fn rename_seed(photos: &Photos, targets: &[usize]) -> Option<String> {
    match targets {
        [] => None,
        [only] => photos
            .record(*only)
            .map(|record| base_name_of(&record.path)),
        _ => Some("{filenamebase}".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::Action;
    use rune::{Mods, TextEdit};

    use super::*;
    use crate::loader::Loader;
    use crate::state::{Folder, Keys};

    fn write_photo_with_companions(folder: &Path, base: &str) {
        for extension in ["NEF", "jpg", "WAV", "xmp"] {
            std::fs::write(folder.join(format!("{base}.{extension}")), b"bytes").unwrap();
        }
    }

    fn state_over(folder: &Path) -> State {
        let folder = Folder::at(folder);
        let items: Arc<[Item]> = library::items_in_folders(&folder.members)
            .unwrap()
            .items
            .into();
        let loader = Arc::new(Loader::new(items.clone(), false));
        let mut state = State::new(&items, loader, Keys::new(None), 1440.0);
        state.browsing.stage_grid_width(868.0);
        state.folder = folder;
        state
    }

    fn photo_position(state: &State, name: &str) -> usize {
        state
            .photos
            .records()
            .iter()
            .position(|record| library::file_name(&record.path) == name)
            .unwrap()
    }

    fn exists(folder: &Path, name: &str) -> bool {
        folder.join(name).exists()
    }

    #[test]
    fn renaming_a_photo_updates_the_library_in_place_and_undo_puts_it_back() {
        let folder = tempfile::tempdir().unwrap();
        write_photo_with_companions(folder.path(), "a");
        write_photo_with_companions(folder.path(), "b");
        let mut state = state_over(folder.path());
        let position = photo_position(&state, "a.NEF");
        state.click(position, Mods::default());
        let mut transaction = Tx::default();

        state.open_rename();
        *state.rename_template_mut().unwrap() = TextEdit::new("final");
        state.apply_rename();
        state.finish_the_file_operation_in_place(&mut transaction);

        let renamed = photo_position(&state, "final.NEF");
        assert_eq!(
            state.photos.records()[renamed]
                .companion
                .as_deref()
                .map(library::file_name),
            Some("final.jpg".to_owned())
        );
        assert!(exists(folder.path(), "final.xmp"));
        assert!(!exists(folder.path(), "a.xmp"));

        state.apply(Action::Undo, &mut transaction);
        state.finish_the_file_operation_in_place(&mut transaction);

        assert!(exists(folder.path(), "a.NEF"));
        assert!(exists(folder.path(), "a.jpg"));
        assert!(exists(folder.path(), "a.WAV"));
        assert!(exists(folder.path(), "a.xmp"));
        assert!(!exists(folder.path(), "final.NEF"));
        photo_position(&state, "a.NEF");
    }

    #[test]
    fn undoing_a_rename_keeps_the_companions_of_the_photos_it_did_not_touch() {
        let folder = tempfile::tempdir().unwrap();
        write_photo_with_companions(folder.path(), "a");
        write_photo_with_companions(folder.path(), "b");
        let mut state = state_over(folder.path());
        let position = photo_position(&state, "a.NEF");
        state.click(position, Mods::default());
        let mut transaction = Tx::default();
        state.open_rename();
        *state.rename_template_mut().unwrap() = TextEdit::new("final");
        state.apply_rename();
        state.finish_the_file_operation_in_place(&mut transaction);

        state.apply(Action::Undo, &mut transaction);
        state.finish_the_file_operation_in_place(&mut transaction);

        let untouched = state.photos.records()[photo_position(&state, "b.NEF")].clone();
        assert_eq!(
            untouched.companion.as_deref().map(library::file_name),
            Some("b.jpg".to_owned())
        );
        assert_eq!(
            untouched.voice_memo.as_deref().map(library::file_name),
            Some("b.WAV".to_owned())
        );
    }

    #[test]
    fn reopening_rename_after_a_cancel_starts_from_a_freshly_seeded_name() {
        let folder = tempfile::tempdir().unwrap();
        write_photo_with_companions(folder.path(), "a");
        let mut state = state_over(folder.path());
        state.click(0, Mods::default());

        state.open_rename();
        *state.rename_template_mut().unwrap() = TextEdit::new("left over");
        state.close_overlay();

        state.open_rename();

        assert_eq!(state.rename_template_mut().unwrap().text, "a");
    }

    #[test]
    fn moving_photos_takes_their_companions_and_undo_brings_them_back() {
        let folder = tempfile::tempdir().unwrap();
        write_photo_with_companions(folder.path(), "a");
        write_photo_with_companions(folder.path(), "b");
        let destination = tempfile::tempdir().unwrap();
        let mut state = state_over(folder.path());
        let position = photo_position(&state, "a.NEF");
        state.click(position, Mods::default());
        let mut transaction = Tx::default();

        state.move_selection_to(destination.path());
        state.finish_the_file_operation_in_place(&mut transaction);

        for extension in ["NEF", "jpg", "WAV", "xmp"] {
            assert!(exists(destination.path(), &format!("a.{extension}")));
            assert!(!exists(folder.path(), &format!("a.{extension}")));
        }
        assert_eq!(state.photos.photo_count(), 1);

        state.apply(Action::Undo, &mut transaction);
        state.finish_the_file_operation_in_place(&mut transaction);

        assert!(exists(folder.path(), "a.NEF"));
        assert!(exists(folder.path(), "a.xmp"));
        assert!(!exists(destination.path(), "a.NEF"));
        assert_eq!(state.photos.photo_count(), 2);
    }

    #[test]
    fn moving_onto_a_taken_name_adds_a_suffix() {
        let folder = tempfile::tempdir().unwrap();
        write_photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(destination.path().join("a.NEF"), b"already here").unwrap();
        let mut state = state_over(folder.path());
        state.click(0, Mods::default());

        state.move_selection_to(destination.path());
        state.finish_the_file_operation_in_place(&mut Tx::default());

        assert_eq!(
            std::fs::read(destination.path().join("a.NEF")).unwrap(),
            b"already here"
        );
        assert!(exists(destination.path(), "a_1.NEF"));
    }

    #[test]
    fn reversed_moves_swap_ends() {
        let moves = vec![MovedFile {
            from: PathBuf::from("/a/b.NEF"),
            to: PathBuf::from("/a/c.NEF"),
        }];
        let reversed = reversed_moves(&moves);
        assert_eq!(reversed[0].from, PathBuf::from("/a/c.NEF"));
        assert_eq!(reversed[0].to, PathBuf::from("/a/b.NEF"));
    }
}
