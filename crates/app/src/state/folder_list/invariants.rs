use super::FolderList;

impl FolderList {
    pub(in crate::state) fn check_invariants(&self, switcher_is_open: bool) {
        if !switcher_is_open {
            return;
        }
        debug_assert!(
            !self.switcher_cards().is_empty(),
            "the folder switcher always offers at least one view"
        );
        debug_assert!(
            self.switcher_selected() < self.switcher_cards().len(),
            "the folder switcher highlights one of its cards"
        );
    }
}

#[cfg(test)]
mod tests {
    use rune::Tx;

    use crate::state::tests::five_column_state;
    use crate::state::{Overlay, SwitcherStep};

    #[test]
    #[should_panic(expected = "the folder switcher always offers at least one view")]
    fn check_invariants_rejects_an_open_folder_switcher_without_any_card() {
        let mut state = five_column_state(3);
        state.overlay.top = Overlay::FolderSwitcher;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the folder switcher highlights one of its cards")]
    fn check_invariants_rejects_a_folder_switcher_highlight_beyond_its_cards() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let mut state = five_column_state(1);
        state.view_only(first.path(), &mut Tx::default());
        state.finish_listing_folders(&mut Tx::default());
        state.view_only(second.path(), &mut Tx::default());
        state.finish_listing_folders(&mut Tx::default());
        state.open_folder_switcher(SwitcherStep::Forward, &mut Tx::default());
        let one_past_the_end = state.folder_list.switcher_cards().len() + 1;
        state.folder_list.stage_switcher_selection(one_past_the_end);

        state.check_invariants();
    }
}
