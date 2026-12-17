use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_core::{ImageId, ImageRecord, Orientation};
use photorig_meta::{Crop, expand_variables};
use rune::{TextEdit, Tx};

use super::{DialogPlace, Overlay, RenameWindow, State, ViewMode};
use crate::file_ops::{self, MovedFile, base_name_of};
use crate::library::{self, Item};
use crate::loader::{Loader, indices_of_files};
use crate::metadata::{KEPT_UNDO_STEPS, OutsideStep, expansion_context};
use crate::state::{Placeholders, Selection, unculled_records};

#[derive(Debug, Clone)]
pub(crate) struct FileUndoStep {
    pub(crate) moves: Vec<MovedFile>,
    pub(crate) left_the_folder: bool,
}

struct RememberedEdits {
    orientations: HashMap<PathBuf, Orientation>,
    crops: HashMap<PathBuf, Crop>,
}

const PREVIEWED_RENAMES: usize = 6;

impl State {
    pub(crate) fn open_delete_confirmation(&mut self) -> bool {
        if self.selected_indices().is_empty() {
            return false;
        }
        self.commit_open_field();
        self.overlay = super::Overlay::ConfirmDelete;
        true
    }

    pub(crate) fn delete_count(&self) -> usize {
        self.selected_indices().len()
    }

    pub(crate) fn confirm_delete(&mut self, transaction: &mut Tx) {
        self.close_overlay();
        let targets: Vec<ImageRecord> = self
            .selected_indices()
            .into_iter()
            .filter_map(|index| self.photos.records.get(index).cloned())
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
            self.show_notice(format!("Deleted {}", counted(deleted)));
        }
        for failure in failures {
            self.report_problem("Cannot delete", &failure);
        }
    }

    pub(crate) fn open_rename(&mut self) -> bool {
        let targets = self.selected_indices();
        let Some(seed) = self.rename_seed(&targets) else {
            return false;
        };
        self.commit_open_field();
        self.overlay = Overlay::Rename(Box::new(RenameWindow::seeded(&seed)));
        true
    }

    fn rename_seed(&self, targets: &[usize]) -> Option<String> {
        match targets {
            [] => None,
            [only] => self
                .photos
                .records
                .get(*only)
                .map(|record| base_name_of(&record.path)),
            _ => Some("{filenamebase}".to_owned()),
        }
    }

    pub(crate) fn rename_template_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay {
            Overlay::Rename(window) => Some(&mut window.template),
            _ => None,
        }
    }

    pub(crate) fn rename_target_count(&self) -> usize {
        self.selected_indices().len()
    }

    pub(crate) fn rename_edits_one_photo(&self) -> bool {
        self.selected_indices().len() == 1
    }

    pub(crate) fn rename_preview(&self) -> Vec<(String, String)> {
        self.selected_indices()
            .into_iter()
            .take(PREVIEWED_RENAMES)
            .enumerate()
            .filter_map(|(position, index)| {
                let record = self.photos.records.get(index)?;
                let base = self.expanded_rename_base(record, position)?;
                let new_name = library::file_name(&file_ops::with_base(&record.path, &base));
                Some((library::file_name(&record.path), new_name))
            })
            .collect()
    }

    pub(crate) fn apply_rename(&mut self, transaction: &mut Tx) {
        let targets: Vec<usize> = self.selected_indices();
        if targets.is_empty() {
            self.close_overlay();
            return;
        }
        self.save_open_field_and_wait_for_metadata();
        let mut moves = Vec::new();
        let mut renamed = 0;
        let mut failures = Vec::new();
        for (position, index) in targets.into_iter().enumerate() {
            let Some(record) = self.photos.records.get(index).cloned() else {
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
            self.show_file_undo_toast(format!("Renamed {}", counted(renamed)));
            self.refresh_order(transaction);
        }
        self.close_overlay();
        for failure in failures {
            self.report_problem("Cannot rename", &failure);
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
        if let Some(record) = self.photos.records.get_mut(index) {
            record.path = renamed_path(moves, &record.path).unwrap_or_else(|| record.path.clone());
            record.companion = record
                .companion
                .as_ref()
                .and_then(|companion| renamed_path(moves, companion));
            record.voice_memo = record
                .voice_memo
                .as_ref()
                .and_then(|memo| renamed_path(moves, memo));
        }
        if let Some(record) = self.photos.records.get(index) {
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
        if self.selected_indices().is_empty() {
            return false;
        }
        let targets: Vec<ImageRecord> = self
            .selected_indices()
            .into_iter()
            .filter_map(|index| self.photos.records.get(index).cloned())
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
            self.show_notice(format!("Copied {}", counted(copied)));
        }
        for failure in failures {
            self.report_problem("Cannot copy", &failure);
        }
        copied > 0
    }

    pub(crate) fn move_selection_to(&mut self, destination: &Path, transaction: &mut Tx) -> bool {
        if self.selected_indices().is_empty() {
            return false;
        }
        let targets: Vec<ImageRecord> = self
            .selected_indices()
            .into_iter()
            .filter_map(|index| self.photos.records.get(index).cloned())
            .filter(|record| !is_in_folder(record, destination))
            .collect();
        if targets.is_empty() {
            self.show_notice("Already in this folder".into());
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
            self.show_file_undo_toast(format!("Moved {}", counted(moved)));
        }
        for failure in failures {
            self.report_problem("Cannot move", &failure);
        }
        moved > 0
    }

    pub(crate) fn undo_latest_file_operation(&mut self, transaction: &mut Tx) -> bool {
        let Some(step) = self.file_undo.pop() else {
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
                self.dismiss_undo_toast();
            }
            Err(failure) => {
                self.report_problem("Cannot undo", &failure);
                self.file_undo.push(step);
                return false;
            }
        }
        true
    }

    fn remember_file_undo(&mut self, step: FileUndoStep) {
        self.file_undo.push(step);
        if self.file_undo.len() > KEPT_UNDO_STEPS {
            self.file_undo.remove(0);
        }
        self.metadata.record_outside(OutsideStep::FileOperation);
    }

    fn adopt_reversed_renames(&mut self, moves: &[MovedFile], transaction: &mut Tx) {
        for index in 0..self.photos.records.len() {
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
        let scroll = self.grid.scroll_offset.get();
        let selected_paths: Vec<PathBuf> = self
            .selected_indices()
            .into_iter()
            .filter_map(|index| self.photos.records.get(index))
            .map(|record| record.path.clone())
            .collect();
        let cursor_path = self
            .photos
            .records
            .get(self.cursor)
            .map(|record| record.path.clone());
        let remembered_edits = self.remember_edits_by_path();
        let items: Arc<[Item]> = match library::items_in_folders(&self.folder.members) {
            Ok(items) => items.into(),
            Err(error) => {
                self.report_problem("Cannot re-read folder", &error);
                return;
            }
        };
        let loader = Loader::new(items.clone(), self.loader.decodes_inline());
        if let Some(waker) = &self.waker {
            loader.set_waker(waker.clone());
        }
        self.loader = Arc::new(loader);
        self.photos.facts_awaited = indices_of_files(&items).len();
        self.photos.records = unculled_records(&items);
        self.reattach_edits_to_relisted_photos(remembered_edits);
        self.forget_caches_keyed_by_old_photo_ids();
        self.thumbnails = Default::default();
        self.loupe.images.clear();
        self.photos.placeholders = Placeholders::default();
        self.ingest.unbind_arrivals();
        self.read_metadata_from_files();
        if let Some(waker) = self.waker.clone() {
            self.connect_metadata_waker(waker);
        }
        self.apply_metadata_settings();
        self.restore_view_after_reload(selected_paths, cursor_path, scroll, transaction);
    }

    fn remember_edits_by_path(&self) -> RememberedEdits {
        RememberedEdits {
            orientations: self.orientations_by_path(),
            crops: self.crops_by_path(),
        }
    }

    fn orientations_by_path(&self) -> HashMap<PathBuf, Orientation> {
        (self.photos.orientations.iter())
            .filter_map(|(&index, &orientation)| {
                let record = self.photos.records.get(index)?;
                Some((record.path.clone(), orientation))
            })
            .collect()
    }

    fn crops_by_path(&self) -> HashMap<PathBuf, Crop> {
        (self.photos.records.iter())
            .filter_map(|record| {
                let crop = self.photos.crops.get(&record.id)?;
                Some((record.path.clone(), *crop))
            })
            .collect()
    }

    fn reattach_edits_to_relisted_photos(&mut self, edits: RememberedEdits) {
        self.photos.orientations = self.orientations_of_relisted_photos(edits.orientations);
        self.photos.crops = self.crops_of_relisted_photos(edits.crops);
    }

    fn orientations_of_relisted_photos(
        &self,
        remembered: HashMap<PathBuf, Orientation>,
    ) -> HashMap<usize, Orientation> {
        (self.photos.records.iter().enumerate())
            .filter_map(|(index, record)| {
                let orientation = remembered.get(&record.path)?;
                Some((index, *orientation))
            })
            .collect()
    }

    fn crops_of_relisted_photos(
        &self,
        remembered: HashMap<PathBuf, Crop>,
    ) -> HashMap<ImageId, Crop> {
        (self.photos.records.iter())
            .filter_map(|record| {
                let crop = remembered.get(&record.path)?;
                Some((record.id, *crop))
            })
            .collect()
    }

    fn forget_caches_keyed_by_old_photo_ids(&mut self) {
        self.photos.shooting_info.clear();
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
            .filter_map(|path| self.index_in_records(path))
            .collect();
        let cursor = cursor_path
            .as_deref()
            .and_then(|path| self.index_in_records(path))
            .or_else(|| selected.first().copied())
            .unwrap_or(0);
        let mut selection = Selection::default();
        selection.select_each(selected);
        if selection.is_empty() && cursor < self.image_count() {
            selection = Selection::only(cursor);
        }
        self.save_open_field_and_adopt(cursor, selection);
        self.show_current_photo_in_inspector();
        self.refresh_order(transaction);
        if self.view_mode == ViewMode::Grid {
            self.grid.scroll_offset.set(scroll);
            transaction.scroll_to_instant("grid", 0.0, scroll);
            self.reveal_cursor_in_grid(transaction);
        }
    }

    fn index_in_records(&self, path: &Path) -> Option<usize> {
        self.photos
            .records
            .iter()
            .position(|record| record.path == path)
            .filter(|&index| !self.photos.placeholders.contains(index))
    }
}

fn is_in_folder(record: &ImageRecord, folder: &Path) -> bool {
    (record.path.parent()).is_some_and(|parent| crate::folder_identity::same_folder(parent, folder))
}

fn renamed_path(moves: &[MovedFile], from: &Path) -> Option<PathBuf> {
    moves
        .iter()
        .find(|one| one.from == from)
        .map(|one| one.to.clone())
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
        state.grid.width = 868.0;
        state.folder = Folder::at(folder);
        state
    }

    fn photo_position(state: &State, name: &str) -> usize {
        state
            .photos
            .records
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
            state.photos.records[renamed]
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
        assert_eq!(state.photos.records.len(), 1);

        state.apply(Action::Undo, &mut transaction);

        assert!(exists(folder.path(), "a.NEF"));
        assert!(exists(folder.path(), "a.xmp"));
        assert!(!exists(destination.path(), "a.NEF"));
        assert_eq!(state.photos.records.len(), 2);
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
        assert_eq!(state.photos.records.len(), 1);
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
