use rune::Tx;

use super::State;

impl State {
    pub(crate) fn close_search(&mut self, transaction: &mut Tx) {
        self.browsing.close_search();
        transaction.blur();
        self.refresh_order(transaction);
    }

    pub(crate) fn filter_by_search_field(&mut self, transaction: &mut Tx) {
        self.browsing.search_for_the_typed_text();
        self.refresh_order(transaction);
    }
}
