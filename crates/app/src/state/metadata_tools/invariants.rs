use super::MetadataTools;

impl MetadataTools {
    pub(in crate::state) fn check_invariants(&self, an_editor_is_open: bool) {
        self.check_no_template_edit_is_set_aside_while_the_editor_is_open(an_editor_is_open);
    }

    fn check_no_template_edit_is_set_aside_while_the_editor_is_open(
        &self,
        an_editor_is_open: bool,
    ) {
        if !an_editor_is_open {
            return;
        }
        debug_assert!(
            self.unsaved_template_edit.is_none(),
            "an open template editor holds the only unsaved edit"
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::state::Overlay;
    use crate::state::tests::five_column_state;

    #[test]
    #[should_panic(expected = "an open template editor holds the only unsaved edit")]
    fn check_invariants_rejects_an_edit_set_aside_while_the_template_editor_is_open() {
        let mut state = five_column_state(3);
        state.overlay.top = Overlay::TemplateEditor(Box::default());
        state
            .metadata_tools
            .stage_unsaved_template_edit(Box::default());

        state.check_invariants();
    }
}
