mod folder_menu;
mod open;
mod staging;

pub(crate) use folder_menu::{FolderMenu, FolderMenuTarget};

use rune::PopupMenuRequest;

enum OpenMenu {
    Photo((f32, f32)),
    Folder(FolderMenu),
    Sort,
    Field(Box<PopupMenuRequest>),
}

pub(crate) struct Menus {
    open: Option<OpenMenu>,
}

impl Menus {
    pub(super) fn new() -> Self {
        Self { open: None }
    }
}

#[cfg(test)]
mod tests {
    use rune::PointerPress;

    use super::*;

    #[test]
    fn opening_a_menu_replaces_the_menu_already_open() {
        let mut menus = Menus::new();
        menus.open_photo_menu(PointerPress { x: 1.0, y: 2.0 });
        menus.open_folder_menu(1, PointerPress { x: 3.0, y: 4.0 });

        assert_eq!(menus.photo_menu(), None);
        assert_eq!(
            menus.folder_menu().map(|menu| menu.target),
            Some(FolderMenuTarget::Row(1))
        );

        menus.open_sort_menu();

        assert_eq!(menus.folder_menu(), None);
        assert!(menus.sort_menu_is_open());
        menus.close_folder_menu();
        assert!(menus.sort_menu_is_open());
    }
}
