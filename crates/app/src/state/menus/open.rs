use rune::PointerPress;

use super::{FolderMenu, FolderMenuTarget, Menus, OpenMenu};

impl Menus {
    pub(crate) fn open_photo_menu(&mut self, press: PointerPress) {
        self.open = Some(OpenMenu::Photo((press.x, press.y)));
    }

    pub(crate) fn photo_menu(&self) -> Option<(f32, f32)> {
        match &self.open {
            Some(OpenMenu::Photo(point)) => Some(*point),
            _ => None,
        }
    }

    pub(crate) fn close_photo_menu(&mut self) {
        if matches!(self.open, Some(OpenMenu::Photo(_))) {
            self.open = None;
        }
    }

    pub(crate) fn open_folder_menu(&mut self, position: usize, press: PointerPress) {
        self.open = Some(OpenMenu::Folder(FolderMenu {
            target: FolderMenuTarget::Row(position),
            point: (press.x, press.y),
        }));
    }

    pub(crate) fn open_all_folders_menu(&mut self, press: PointerPress) {
        self.open = Some(OpenMenu::Folder(FolderMenu {
            target: FolderMenuTarget::All,
            point: (press.x, press.y),
        }));
    }

    pub(crate) fn folder_menu(&self) -> Option<&FolderMenu> {
        match &self.open {
            Some(OpenMenu::Folder(menu)) => Some(menu),
            _ => None,
        }
    }

    pub(in crate::state) fn folder_menu_row(&self) -> Option<usize> {
        match self.folder_menu()?.target {
            FolderMenuTarget::Row(position) => Some(position),
            FolderMenuTarget::All => None,
        }
    }

    pub(in crate::state) fn take_folder_row(&mut self) -> Option<usize> {
        let position = self.folder_menu_row()?;
        self.open = None;
        Some(position)
    }

    pub(crate) fn close_folder_menu(&mut self) {
        if matches!(self.open, Some(OpenMenu::Folder(_))) {
            self.open = None;
        }
    }

    pub(crate) fn open_sort_menu(&mut self) {
        self.open = Some(OpenMenu::Sort);
    }

    pub(crate) fn sort_menu_is_open(&self) -> bool {
        matches!(self.open, Some(OpenMenu::Sort))
    }

    pub(crate) fn close_sort_menu(&mut self) {
        if matches!(self.open, Some(OpenMenu::Sort)) {
            self.open = None;
        }
    }

    pub(in crate::state) fn close_all(&mut self) {
        self.open = None;
    }

    pub(in crate::state) fn has_an_open_menu(&self) -> bool {
        self.open.is_some()
    }
}
