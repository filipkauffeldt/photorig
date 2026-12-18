use super::Menus;

impl Menus {
    pub(crate) fn stage_sort_menu_open(&mut self, open: bool) {
        match open {
            true => self.open_sort_menu(),
            false => self.close_sort_menu(),
        }
    }
}
