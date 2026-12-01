use rune::{TextEdit, Tx};

use super::State;

pub(crate) struct Search {
    pub(crate) open: bool,
    pub(crate) edit: TextEdit,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            open: false,
            edit: TextEdit::new(""),
        }
    }
}

impl State {
    pub(crate) fn open_search(&mut self) {
        self.search.open = true;
        self.search.edit.focused = true;
    }

    pub(crate) fn close_search(&mut self, transaction: &mut Tx) {
        self.search = Search::default();
        transaction.blur();
        self.filter.search_text.clear();
        self.refresh_order(transaction);
    }

    pub(crate) fn filter_by_search_field(&mut self, transaction: &mut Tx) {
        self.filter.search_text = self.search.edit.text.clone();
        self.refresh_order(transaction);
    }
}
