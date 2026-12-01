use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::NaiveDateTime;
use cull_core::ImageRecord;
use cull_meta::{expand_variables, shift_capture_time};
use rune::{FileDialogOptions, Tx};

use super::{LatestChange, RenameWindow, ShiftWindow, State, ViewMode};
use crate::file_ops::{self, MovedFile, base_name_of};
use crate::library::{self, Item};
use crate::loader::Loader;
use crate::metadata::expansion_context;
use crate::state::{Placeholders, Selection, unculled_records};

#[derive(Debug, Clone)]
pub(crate) struct FileUndoStep {
    pub(crate) moves: Vec<MovedFile>,
    pub(crate) left_the_folder: bool,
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
            .filter_map(|index| self.records.get(index).cloned())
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
        if targets.is_empty() {
            return false;
        }
        let seed = match targets.len() {
            1 => base_name_of(&self.records[targets[0]].path),
            _ => "{filenamebase}".to_owned(),
        };
        self.commit_open_field();
        self.rename_window = RenameWindow {
            template: rune::TextEdit::new(&seed),
        };
        self.overlay = super::Overlay::Rename;
        true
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
                let record = self.records.get(index)?;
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
            let Some(record) = self.records.get(index).cloned() else {
                continue;
            };
            let Some(base) = self.expanded_rename_base(&record, position) else {
                continue;
            };
            match file_ops::rename_photo(&record, &base) {
                Ok(renamed_files) => {
                    self.adopt_renamed_paths(index, &renamed_files);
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
        let template = self.rename_window.template.text.clone();
        let fields = self.metadata.fields(record.id).cloned().unwrap_or_default();
        let mut context = expansion_context(record, &fields);
        context.sequence = Some(position as u64 + 1);
        let base = expand_variables(&template, &context).text;
        (!base.trim().is_empty()).then_some(base)
    }

    fn adopt_renamed_paths(&mut self, index: usize, moves: &[MovedFile]) {
        if let Some(record) = self.records.get_mut(index) {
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
        if let Some(record) = self.records.get(index) {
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
        let options = FileDialogOptions {
            title: title.into(),
            ..FileDialogOptions::default()
        };
        transaction.open_folder(options, move |state: &mut State, chosen, transaction| {
            transaction.instant();
            let Ok(Some(destination)) = chosen else {
                return;
            };
            match moving {
                true => {
                    state.move_selection_to(&destination, transaction);
                }
                false => {
                    state.copy_selection_to(&destination);
                }
            }
        });
    }

    pub(crate) fn copy_selection_to(&mut self, destination: &Path) -> bool {
        if self.selected_indices().is_empty() {
            return false;
        }
        let targets: Vec<ImageRecord> = self
            .selected_indices()
            .into_iter()
            .filter_map(|index| self.records.get(index).cloned())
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
            let arrives_in_this_folder = Some(destination) == self.folder.path.as_deref();
            if arrives_in_this_folder {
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
        if Some(destination) == self.folder.path.as_deref() {
            self.show_notice("Already in this folder".into());
            return false;
        }
        if self.selected_indices().is_empty() {
            return false;
        }
        self.save_open_field_and_wait_for_metadata();
        let targets: Vec<ImageRecord> = self
            .selected_indices()
            .into_iter()
            .filter_map(|index| self.records.get(index).cloned())
            .collect();
        let mut moves = Vec::new();
        let mut moved = 0;
        let mut failures = Vec::new();
        for record in &targets {
            match file_ops::move_photo(record, destination) {
                Ok(moved_files) => {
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

    pub(crate) fn open_shift_time(&mut self) -> bool {
        if self.selected_indices().is_empty() {
            return false;
        }
        self.commit_open_field();
        self.shift_window = ShiftWindow::default();
        self.overlay = super::Overlay::ShiftTime;
        true
    }

    pub(crate) fn set_shift_direction(&mut self, backwards: bool) {
        self.shift_window.backwards = backwards;
    }

    pub(crate) fn shift_goes_backwards(&self) -> bool {
        self.shift_window.backwards
    }

    pub(crate) fn shift_offset_seconds(&self) -> i64 {
        let sign = match self.shift_window.backwards {
            true => -1,
            false => 1,
        };
        let seconds_of = |text: &str, most: i64| {
            text.trim()
                .chars()
                .take(3)
                .filter(|character| character.is_ascii_digit())
                .collect::<String>()
                .parse::<i64>()
                .map(|value| value.min(most))
                .unwrap_or(0)
        };
        let hours = seconds_of(&self.shift_window.hours.text, 999);
        let minutes = seconds_of(&self.shift_window.minutes.text, 59);
        let seconds = seconds_of(&self.shift_window.seconds.text, 59);
        sign * (hours * 3600 + minutes * 60 + seconds)
    }

    pub(crate) fn shifted_time_preview(&self) -> Option<(NaiveDateTime, NaiveDateTime)> {
        let record = self.records.get(self.cursor)?;
        let before = record.capture_time?;
        let after = before
            .checked_add_signed(chrono::TimeDelta::seconds(self.shift_offset_seconds()))
            .filter(|&after| after != before)?;
        Some((before, after))
    }

    pub(crate) fn shift_target_count(&self) -> usize {
        self.selected_indices()
            .into_iter()
            .filter(|&index| self.records.get(index).is_some_and(has_a_clock_time))
            .count()
    }

    pub(crate) fn apply_shift_capture_time(&mut self, transaction: &mut Tx) -> bool {
        let offset = self.shift_offset_seconds();
        let targets: Vec<usize> = self
            .selected_indices()
            .into_iter()
            .filter(|&index| self.records.get(index).is_some_and(has_a_clock_time))
            .collect();
        if offset == 0 || targets.is_empty() {
            return false;
        }
        let mut shifted = 0;
        let mut failures = Vec::new();
        for index in targets {
            let record = self.records[index].clone();
            let Some(before) = record.capture_time else {
                continue;
            };
            match shift_capture_time(&record.path, before, offset) {
                Ok(Some(shift)) => {
                    self.records[index].capture_time = Some(shift.after);
                    shifted += 1;
                }
                Ok(None) => {}
                Err(failure) => failures.push(failure),
            }
        }
        self.close_overlay();
        if shifted > 0 {
            self.show_notice(format!("Shifted {}", counted(shifted)));
            if self.settings.general.sort == crate::settings::SortOrder::CaptureTime {
                self.refresh_order(transaction);
            }
        }
        for failure in failures {
            self.report_problem("Cannot shift capture time", &failure);
        }
        shifted > 0
    }

    pub(crate) fn undo_latest_file_operation(&mut self, transaction: &mut Tx) -> bool {
        let Some(step) = self.file_undo.pop() else {
            return false;
        };
        match file_ops::rename_back(&step.moves) {
            Ok(()) => {
                match step.left_the_folder {
                    true => self.reload_folder_keeping_view(transaction),
                    false => self.adopt_reversed_renames(&step.moves, transaction),
                }
                self.latest_change = LatestChange::Metadata;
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

    pub(crate) fn undo_reaches_files(&self) -> bool {
        self.latest_change == LatestChange::Files && !self.file_undo.is_empty()
    }

    fn remember_file_undo(&mut self, step: FileUndoStep) {
        self.file_undo.push(step);
        self.latest_change = LatestChange::Files;
    }

    fn adopt_reversed_renames(&mut self, moves: &[MovedFile], transaction: &mut Tx) {
        for index in 0..self.records.len() {
            self.adopt_renamed_paths(index, &reversed_moves(moves));
        }
        self.refresh_order(transaction);
    }

    fn save_open_field_and_wait_for_metadata(&mut self) {
        self.commit_open_field();
        self.metadata.wait_for_saves();
    }

    fn reload_folder_keeping_view(&mut self, transaction: &mut Tx) {
        let Some(folder) = self.folder.path.clone() else {
            return;
        };
        let scroll = self.grid.scroll_offset.get();
        let selected_paths: Vec<PathBuf> = self
            .selected_indices()
            .into_iter()
            .filter_map(|index| self.records.get(index))
            .map(|record| record.path.clone())
            .collect();
        let cursor_path = self
            .records
            .get(self.cursor)
            .map(|record| record.path.clone());
        let items: Arc<[Item]> = match library::items_in_folder(&folder) {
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
        self.records = unculled_records(&items);
        self.thumbnails = Default::default();
        self.loupe.images.clear();
        self.placeholders = Placeholders::default();
        self.ingest.unbind_arrivals();
        self.read_metadata_from_files();
        if let Some(waker) = self.waker.clone() {
            self.connect_metadata_waker(waker);
        }
        self.apply_metadata_settings();
        self.restore_view_after_reload(selected_paths, cursor_path, scroll, transaction);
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
        self.records
            .iter()
            .position(|record| record.path == path)
            .filter(|&index| !self.placeholders.contains(index))
    }
}

fn has_a_clock_time(record: &ImageRecord) -> bool {
    record.capture_time.is_some()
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
    use cull_core::Action;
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
        state.rename_window.template = TextEdit::new("final");
        state.apply_rename(&mut transaction);

        let renamed = photo_position(&state, "final.NEF");
        assert_eq!(
            state.records[renamed]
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
        assert_eq!(state.records.len(), 1);

        state.apply(Action::Undo, &mut transaction);

        assert!(exists(folder.path(), "a.NEF"));
        assert!(exists(folder.path(), "a.xmp"));
        assert!(!exists(destination.path(), "a.NEF"));
        assert_eq!(state.records.len(), 2);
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
        assert_eq!(state.records.len(), 1);
    }

    #[test]
    fn the_offset_reads_the_form_and_respects_the_sign() {
        let mut state = crate::state::tests::five_column_state(1);
        state.shift_window.hours.text = "2".into();
        state.shift_window.minutes.text = "5".into();
        state.shift_window.seconds.text = "30".into();
        assert_eq!(state.shift_offset_seconds(), 7530);
        state.set_shift_direction(true);
        assert_eq!(state.shift_offset_seconds(), -7530);
    }

    #[test]
    fn minute_and_second_fields_never_pass_fifty_nine() {
        let mut state = crate::state::tests::five_column_state(1);
        state.shift_window.hours.text = "99".into();
        state.shift_window.minutes.text = "75".into();
        state.shift_window.seconds.text = "75".into();
        assert_eq!(state.shift_offset_seconds(), 99 * 3600 + 59 * 60 + 59);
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
