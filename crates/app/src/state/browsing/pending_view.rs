use super::{Browsing, RememberedView};

impl Browsing {
    pub(in crate::state) fn wait_to_restore(&mut self, view: Option<RememberedView>) {
        self.pending_view = view;
    }

    pub(in crate::state) fn show_filter_of_the_pending_view(&mut self) -> Option<RememberedView> {
        let view = self.pending_view.take()?;
        self.show_filter_and_search(view.filter.clone(), view.search_is_open);
        Some(view)
    }

    pub(in crate::state) fn pending_view(&self) -> Option<&RememberedView> {
        self.pending_view.as_ref()
    }

    pub(in crate::state) fn untouched_pending_view(&self) -> Option<&RememberedView> {
        self.pending_view()
            .filter(|_| self.cursor_follows_the_first_photo)
    }

    #[cfg(test)]
    pub(crate) fn is_waiting_to_restore_a_view(&self) -> bool {
        self.pending_view.is_some()
    }
}
