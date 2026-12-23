use std::path::PathBuf;

use rune::{PointerPress, Tx};

use super::folder_list::folder_with_those_nested_under_it;
use super::{FolderList, FolderMenuTarget, State};
use crate::state::FolderRow;

pub(crate) fn folders_removed_with_the_subfolders_of_the_menu_target(
    target: FolderMenuTarget,
    folder_list: &FolderList,
) -> Option<usize> {
    let position = match target {
        FolderMenuTarget::Row(position) => position,
        FolderMenuTarget::All => return None,
    };
    let removed = folder_with_those_nested_under_it(folder_list.rows(), position).len();
    (removed > 1).then_some(removed)
}

impl State {
    pub(crate) fn open_photo_menu(
        &mut self,
        index: usize,
        press: PointerPress,
        transaction: &mut Tx,
    ) {
        if self.photos.placeholders().contains(index) {
            return;
        }
        transaction.instant();
        self.browsing.leave_the_cursor_to_the_user();
        if !self.browsing.selection().contains(index) {
            self.click(index, rune::Mods::default());
        }
        self.menus.open_photo_menu(press);
    }

    pub(crate) fn open_sort_menu(&mut self, transaction: &mut Tx) {
        transaction.instant();
        self.browsing.leave_the_cursor_to_the_user();
        self.menus.open_sort_menu();
    }

    fn take_folder_menu_target(&mut self) -> Option<FolderRow> {
        let position = self.menus.take_folder_row()?;
        self.folder_list.row_at(position).cloned()
    }

    pub(crate) fn reveal_folder_menu_target(&mut self, transaction: &mut Tx) {
        let Some(folder) = self.take_folder_menu_target() else {
            return;
        };
        if let Err(error) = transaction.open_path(&folder.path) {
            self.notices.report_problem("Cannot show folder", &error);
        }
    }

    pub(crate) fn remove_folder_menu_target_from_list(&mut self, transaction: &mut Tx) {
        let Some(folder) = self.take_folder_menu_target() else {
            return;
        };
        self.close_folder(&folder.path, transaction);
    }

    pub(crate) fn remove_folder_menu_target_with_subfolders(&mut self, transaction: &mut Tx) {
        let Some(position) = self.menus.folder_menu_row() else {
            return;
        };
        self.menus.close_folder_menu();
        let removed: Vec<PathBuf> =
            folder_with_those_nested_under_it(self.folder_list.rows(), position)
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
        state.folder_list.history.recent_folders = folders.clone();
        state.refresh_recent_folders();

        state
            .menus
            .open_folder_menu(1, rune::PointerPress { x: 10.0, y: 10.0 });
        state.remove_folder_menu_target_from_list(&mut rune::Tx::default());

        assert_eq!(
            state.folder_list.history.recent_folders,
            [folders[0].clone(), folders[2].clone()]
        );
        assert_eq!(state.folder_list.rows().len(), 2);
    }
}
