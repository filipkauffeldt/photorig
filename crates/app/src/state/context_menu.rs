use std::path::PathBuf;

use rune::{PointerPress, TextEdit, Tx};

use super::State;
use super::folder_nesting::folder_with_those_nested_under_it;
use crate::state::FolderRow;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FolderMenu {
    pub(crate) target: FolderMenuTarget,
    pub(crate) point: (f32, f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FolderMenuTarget {
    Row(usize),
    All,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RenameWindow {
    pub(crate) template: TextEdit,
}

#[derive(Debug, Clone)]
pub(crate) struct ShiftWindow {
    pub(crate) backwards: bool,
    pub(crate) hours: TextEdit,
    pub(crate) minutes: TextEdit,
    pub(crate) seconds: TextEdit,
}

impl Default for ShiftWindow {
    fn default() -> Self {
        Self {
            backwards: false,
            hours: TextEdit::new("0"),
            minutes: TextEdit::new("0"),
            seconds: TextEdit::new("0"),
        }
    }
}

impl State {
    pub(crate) fn open_photo_menu(
        &mut self,
        index: usize,
        press: PointerPress,
        transaction: &mut Tx,
    ) {
        if self.placeholders.contains(index) {
            return;
        }
        transaction.instant();
        self.leave_the_cursor_to_the_user();
        if !self.selection.contains(index) {
            self.click(index, rune::Mods::default());
        }
        self.photo_menu = Some((press.x, press.y));
    }

    pub(crate) fn close_photo_menu(&mut self) {
        self.photo_menu = None;
    }

    pub(crate) fn open_folder_menu(&mut self, position: usize, press: PointerPress) {
        self.folder_menu = Some(FolderMenu {
            target: FolderMenuTarget::Row(position),
            point: (press.x, press.y),
        });
    }

    pub(crate) fn open_all_folders_menu(&mut self, press: PointerPress) {
        self.folder_menu = Some(FolderMenu {
            target: FolderMenuTarget::All,
            point: (press.x, press.y),
        });
    }

    pub(crate) fn close_folder_menu(&mut self) {
        self.folder_menu = None;
    }

    pub(crate) fn open_sort_menu(&mut self, transaction: &mut Tx) {
        transaction.instant();
        self.leave_the_cursor_to_the_user();
        self.sort_menu_open = true;
    }

    pub(crate) fn close_sort_menu(&mut self) {
        self.sort_menu_open = false;
    }

    pub(crate) fn open_template_menu(&mut self, press: PointerPress) {
        self.template_menu = Some((press.x, press.y));
    }

    pub(crate) fn close_template_menu(&mut self) {
        self.template_menu = None;
    }

    fn take_folder_menu_target(&mut self) -> Option<FolderRow> {
        let position = self.row_of_the_folder_menu()?;
        self.folder_menu = None;
        self.recent_folders.get(position).cloned()
    }

    fn row_of_the_folder_menu(&self) -> Option<usize> {
        match self.folder_menu.as_ref()?.target {
            FolderMenuTarget::Row(position) => Some(position),
            FolderMenuTarget::All => None,
        }
    }

    pub(crate) fn reveal_folder_menu_target(&mut self, transaction: &mut Tx) {
        let Some(folder) = self.take_folder_menu_target() else {
            return;
        };
        if let Err(error) = transaction.open_path(&folder.path) {
            self.report_problem("Cannot show folder", &error);
        }
    }

    pub(crate) fn remove_folder_menu_target_from_list(&mut self, transaction: &mut Tx) {
        let Some(folder) = self.take_folder_menu_target() else {
            return;
        };
        self.close_folder(&folder.path, transaction);
    }

    pub(crate) fn folders_removed_with_the_subfolders_of_the_menu_target(&self) -> Option<usize> {
        let position = self.row_of_the_folder_menu()?;
        let removed = folder_with_those_nested_under_it(&self.recent_folders, position).len();
        (removed > 1).then_some(removed)
    }

    pub(crate) fn remove_folder_menu_target_with_subfolders(&mut self, transaction: &mut Tx) {
        let Some(position) = self.row_of_the_folder_menu() else {
            return;
        };
        self.folder_menu = None;
        let removed: Vec<PathBuf> =
            folder_with_those_nested_under_it(&self.recent_folders, position)
                .iter()
                .map(|row| row.path.clone())
                .collect();
        self.close_folders(&removed, transaction);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::state::tests::five_column_state;

    #[test]
    fn removing_a_folder_from_the_list_drops_only_that_entry() {
        let root = tempfile::tempdir().unwrap();
        let folders: Vec<PathBuf> = ["match", "sub", "other"]
            .iter()
            .map(|name| root.path().join(name))
            .collect();
        for folder in &folders {
            std::fs::create_dir(folder).unwrap();
        }
        let mut state = five_column_state(1);
        state.settings.recent_folders = folders.clone();
        state.refresh_recent_folders();

        state.open_folder_menu(1, rune::PointerPress { x: 10.0, y: 10.0 });
        state.remove_folder_menu_target_from_list(&mut rune::Tx::default());

        assert_eq!(
            state.settings.recent_folders,
            [folders[0].clone(), folders[2].clone()]
        );
        assert_eq!(state.recent_folders.len(), 2);
    }
}
