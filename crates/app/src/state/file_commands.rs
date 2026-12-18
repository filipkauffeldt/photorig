use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_core::ImageRecord;
use photorig_meta::expand_variables;
use rune::{TextEdit, Tx};

use super::{DialogPlace, Overlay, Photos, RenameWindow, State, ViewMode};
use crate::file_ops::{self, MovedFile, base_name_of};
use crate::library::{self, Item};
use crate::loader::Loader;
use crate::metadata::{KEPT_UNDO_STEPS, OutsideStep, expansion_context};
use crate::state::Selection;

#[derive(Debug, Clone)]
pub(crate) struct FileUndoStep {
    pub(crate) moves: Vec<MovedFile>,
    pub(crate) left_the_folder: bool,
}

const PREVIEWED_RENAMES: usize = 6;

impl State {
    pub(crate) fn open_delete_confirmation(&mut self) -> bool {
        if self.browsing.action_targets().is_empty() {
            return false;
        }
        self.commit_open_field();
        self.overlay = super::Overlay::ConfirmDelete;
        true
    }

    pub(crate) fn delete_count(&self) -> usize {
        self.browsing.action_targets().len()
    }

    pub(crate) fn confirm_delete(&mut self, transaction: &mut Tx) {
        self.close_overlay();
        let targets: Vec<ImageRecord> = self
            .browsing
            .action_targets()
            .into_iter()
            .filter_map(|index| self.photos.record(index).cloned())
            .collect();
        self.save_open_field_and_wait_for_metadata();
        let mut deleted = 0;
        let mut failures = Vec::new();
        for record in &targets {
            match file_ops::delete_photo(record, self.trash) {
                Ok(()) => deleted += 1,
                Err(failure) => failures.push(failure),
            }
        }
        if deleted > 0 {
            self.reload_folder_keeping_view(transaction);
            self.notices
                .show_notice(format!("Deleted {}", counted(deleted)));
        }
        for failure in failures {
            self.notices.report_problem("Cannot delete", &failure);
        }
    }

    pub(crate) fn open_rename(&mut self) -> bool {
        let targets = self.browsing.action_targets();
        let Some(seed) = rename_seed(&self.photos, &targets) else {
            return false;
        };
        self.commit_open_field();
        self.overlay = Overlay::Rename(Box::new(RenameWindow::seeded(&seed)));
        true
    }

    pub(crate) fn rename_template_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay {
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

    pub(crate) fn apply_rename(&mut self, transaction: &mut Tx) {
        let targets: Vec<usize> = self.browsing.action_targets();
        if targets.is_empty() {
            self.close_overlay();
            return;
        }
        self.save_open_field_and_wait_for_metadata();
        let mut moves = Vec::new();
        let mut renamed = 0;
        let mut failures = Vec::new();
        for (position, index) in targets.into_iter().enumerate() {
            let Some(record) = self.photos.record(index).cloned() else {
                continue;
            };
            let Some(base) = self.expanded_rename_base(&record, position) else {
                continue;
            };
            match file_ops::rename_photo(&record, &base) {
                Ok(renamed_files) => {
                    self.adopt_renamed_paths(index, &renamed_files);
                    self.uploads.carry_marks_along(&renamed_files);
                    moves.extend(renamed_files);
                    renamed += 1;
                }
                Err(failure) => failures.push(failure),
            }
        }
        if renamed > 0 {
            self.remember_file_undo(FileUndoStep {
                moves,
                left_the_folder: false,
            });
            self.notices
                .show_file_undo_toast(format!("Renamed {}", counted(renamed)));
            self.refresh_order(transaction);
        }
        self.close_overlay();
        for failure in failures {
            self.notices.report_problem("Cannot rename", &failure);
        }
    }

    fn expanded_rename_base(&self, record: &ImageRecord, position: usize) -> Option<String> {
        let Overlay::Rename(window) = &self.overlay else {
            return None;
        };
        let template = window.template.text.clone();
        let fields = self.metadata.fields(record.id).cloned().unwrap_or_default();
        let mut context = expansion_context(record, &fields);
        context.sequence = Some(position as u64 + 1);
        let base = expand_variables(&template, &context).text;
        (!base.trim().is_empty()).then_some(base)
    }

    fn adopt_renamed_paths(&mut self, index: usize, moves: &[MovedFile]) {
        if let Some(record) = self.photos.rename_files(index, moves) {
            self.loader.replace(index, item_of(record));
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
            move |state, destination, transaction| match moving {
                true => {
                    state.move_selection_to(&destination, transaction);
                }
                false => {
                    state.copy_selection_to(&destination);
                }
            },
        );
    }

    pub(crate) fn copy_selection_to(&mut self, destination: &Path) -> bool {
        if self.browsing.action_targets().is_empty() {
            return false;
        }
        let targets: Vec<ImageRecord> = self
            .browsing
            .action_targets()
            .into_iter()
            .filter_map(|index| self.photos.record(index).cloned())
            .collect();
        let mut copied = 0;
        let mut failures = Vec::new();
        for record in &targets {
            match file_ops::copy_photo(record, destination) {
                Ok(_) => copied += 1,
                Err(failure) => failures.push(failure),
            }
        }
        if copied > 0 {
            if self.folder.holds(destination) {
                self.reload_folder_keeping_view(&mut Tx::default());
            }
            self.notices
                .show_notice(format!("Copied {}", counted(copied)));
        }
        for failure in failures {
            self.notices.report_problem("Cannot copy", &failure);
        }
        copied > 0
    }

    pub(crate) fn move_selection_to(&mut self, destination: &Path, transaction: &mut Tx) -> bool {
        if self.browsing.action_targets().is_empty() {
            return false;
        }
        let targets: Vec<ImageRecord> = self
            .browsing
            .action_targets()
            .into_iter()
            .filter_map(|index| self.photos.record(index).cloned())
            .filter(|record| !is_in_folder(record, destination))
            .collect();
        if targets.is_empty() {
            self.notices.show_notice("Already in this folder".into());
            return false;
        }
        self.save_open_field_and_wait_for_metadata();
        let mut moves = Vec::new();
        let mut moved = 0;
        let mut failures = Vec::new();
        for record in &targets {
            match file_ops::move_photo(record, destination) {
                Ok(moved_files) => {
                    self.uploads.carry_marks_along(&moved_files);
                    moves.extend(moved_files);
                    moved += 1;
                }
                Err(failure) => failures.push(failure),
            }
        }
        if moved > 0 {
            self.remember_file_undo(FileUndoStep {
                moves,
                left_the_folder: true,
            });
            self.reload_folder_keeping_view(transaction);
            self.notices
                .show_file_undo_toast(format!("Moved {}", counted(moved)));
        }
        for failure in failures {
            self.notices.report_problem("Cannot move", &failure);
        }
        moved > 0
    }

    pub(crate) fn undo_latest_file_operation(&mut self, transaction: &mut Tx) -> bool {
        let Some(step) = self.file_history.file_undo.pop() else {
            return false;
        };
        match file_ops::rename_back(&step.moves) {
            Ok(()) => {
                self.uploads.carry_marks_along(&reversed_moves(&step.moves));
                self.metadata
                    .forget_latest_outside(OutsideStep::FileOperation);
                match step.left_the_folder {
                    true => self.reload_folder_keeping_view(transaction),
                    false => self.adopt_reversed_renames(&step.moves, transaction),
                }
                self.notices.dismiss_undo_toast();
            }
            Err(failure) => {
                self.notices.report_problem("Cannot undo", &failure);
                self.file_history.file_undo.push(step);
                return false;
            }
        }
        true
    }

    fn remember_file_undo(&mut self, step: FileUndoStep) {
        self.file_history.file_undo.push(step);
        if self.file_history.file_undo.len() > KEPT_UNDO_STEPS {
            self.file_history.file_undo.remove(0);
        }
        self.metadata.record_outside(OutsideStep::FileOperation);
    }

    fn adopt_reversed_renames(&mut self, moves: &[MovedFile], transaction: &mut Tx) {
        for index in 0..self.photos.image_count() {
            self.adopt_renamed_paths(index, &reversed_moves(moves));
        }
        self.refresh_order(transaction);
    }

    fn save_open_field_and_wait_for_metadata(&mut self) {
        self.commit_open_field();
        self.metadata.wait_for_saves();
    }

    fn reload_folder_keeping_view(&mut self, transaction: &mut Tx) {
        if self.folder.members.is_empty() {
            return;
        }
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
        let items: Arc<[Item]> = match library::items_in_folders(&self.folder.members) {
            Ok(items) => items.into(),
            Err(error) => {
                self.notices.report_problem("Cannot re-read folder", &error);
                return;
            }
        };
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
        self.histograms.clear();
        self.histogram_awaited = None;
    }

    fn restore_view_after_reload(
        &mut self,
        selected_paths: Vec<PathBuf>,
        cursor_path: Option<PathBuf>,
        scroll: f32,
        transaction: &mut Tx,
    ) {
        let selected: Vec<usize> = selected_paths
            .iter()
            .filter_map(|path| self.photos.index_of_path(path))
            .collect();
        let cursor = cursor_path
            .as_deref()
            .and_then(|path| self.photos.index_of_path(path))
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

fn is_in_folder(record: &ImageRecord, folder: &Path) -> bool {
    (record.path.parent()).is_some_and(|parent| crate::folder_identity::same_folder(parent, folder))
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

fn counted(count: usize) -> String {
    match count {
        1 => "1 photo".to_owned(),
        _ => format!("{count} photos"),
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
        let items: Arc<[Item]> = library::items_in_folder(folder).unwrap().into();
        let loader = Arc::new(Loader::new(items.clone(), false));
        let mut state = State::new(&items, loader, Keys::new(None), 1440.0);
        state.browsing.stage_grid_width(868.0);
        state.folder = Folder::at(folder);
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

    fn remove_instead_of_trashing(paths: &[PathBuf]) -> std::io::Result<()> {
        for path in paths {
            std::fs::remove_file(path)?;
        }
        Ok(())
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
        state.apply_rename(&mut transaction);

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

        assert!(exists(folder.path(), "a.NEF"));
        assert!(exists(folder.path(), "a.jpg"));
        assert!(exists(folder.path(), "a.WAV"));
        assert!(exists(folder.path(), "a.xmp"));
        assert!(!exists(folder.path(), "final.NEF"));
        photo_position(&state, "a.NEF");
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

        state.move_selection_to(destination.path(), &mut transaction);

        for extension in ["NEF", "jpg", "WAV", "xmp"] {
            assert!(exists(destination.path(), &format!("a.{extension}")));
            assert!(!exists(folder.path(), &format!("a.{extension}")));
        }
        assert_eq!(state.photos.image_count(), 1);

        state.apply(Action::Undo, &mut transaction);

        assert!(exists(folder.path(), "a.NEF"));
        assert!(exists(folder.path(), "a.xmp"));
        assert!(!exists(destination.path(), "a.NEF"));
        assert_eq!(state.photos.image_count(), 2);
    }

    #[test]
    fn moving_onto_a_taken_name_adds_a_suffix() {
        let folder = tempfile::tempdir().unwrap();
        write_photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(destination.path().join("a.NEF"), b"already here").unwrap();
        let mut state = state_over(folder.path());
        state.click(0, Mods::default());

        state.move_selection_to(destination.path(), &mut Tx::default());

        assert_eq!(
            std::fs::read(destination.path().join("a.NEF")).unwrap(),
            b"already here"
        );
        assert!(exists(destination.path(), "a_1.NEF"));
    }

    #[test]
    fn deleting_trashes_the_photo_with_its_companions_and_keeps_the_others() {
        let folder = tempfile::tempdir().unwrap();
        write_photo_with_companions(folder.path(), "a");
        write_photo_with_companions(folder.path(), "b");
        let mut state = state_over(folder.path());
        state.trash = remove_instead_of_trashing;
        let position = photo_position(&state, "a.NEF");
        state.click(position, Mods::default());
        let mut transaction = Tx::default();

        state.open_delete_confirmation();
        state.confirm_delete(&mut transaction);

        for extension in ["NEF", "jpg", "WAV", "xmp"] {
            assert!(!exists(folder.path(), &format!("a.{extension}")));
            assert!(exists(folder.path(), &format!("b.{extension}")));
        }
        assert_eq!(state.photos.image_count(), 1);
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
