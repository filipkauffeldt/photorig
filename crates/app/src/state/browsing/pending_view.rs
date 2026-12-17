use super::Browsing;

impl Browsing {
    #[cfg(test)]
    pub(crate) fn is_waiting_to_restore_a_view(&self) -> bool {
        self.pending_view.is_some()
    }
}
