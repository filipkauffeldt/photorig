use super::code_viewer::CodeViewer;
use super::find_replace::FindReplace;
use super::{ExportDialog, Overlay, SettingsWindow, TemplateEditor, UploadDialog};

#[derive(Default)]
pub(crate) struct OverlayStack {
    pub(crate) top: Overlay,
    beneath: Vec<Overlay>,
}

impl OverlayStack {
    pub(crate) fn open_over(&mut self, dialog: Overlay) {
        let opened_over = std::mem::replace(&mut self.top, dialog);
        if !matches!(opened_over, Overlay::None) {
            self.beneath.push(opened_over);
        }
    }

    pub(super) fn close_the_top(&mut self) -> Overlay {
        let uncovered = self.beneath.pop().unwrap_or(Overlay::None);
        std::mem::replace(&mut self.top, uncovered)
    }

    pub(super) fn close_all(&mut self) -> Vec<Overlay> {
        let top = std::mem::take(&mut self.top);
        let mut closed = std::mem::take(&mut self.beneath);
        closed.push(top);
        closed
    }

    pub(super) fn remove_beneath(&mut self, is_removed: fn(&Overlay) -> bool) {
        self.beneath.retain(|dialog| !is_removed(dialog));
    }

    pub(crate) fn settings_window(&self) -> Option<&SettingsWindow> {
        self.find_in_the_stack(Overlay::settings_window)
    }

    pub(crate) fn settings_window_mut(&mut self) -> Option<&mut SettingsWindow> {
        self.find_in_the_stack_mut(Overlay::settings_window_mut)
    }

    pub(crate) fn upload_dialog(&self) -> Option<&UploadDialog> {
        self.find_in_the_stack(Overlay::upload_dialog)
    }

    pub(crate) fn upload_dialog_mut(&mut self) -> Option<&mut UploadDialog> {
        self.find_in_the_stack_mut(Overlay::upload_dialog_mut)
    }

    pub(crate) fn template_editor(&self) -> Option<&TemplateEditor> {
        self.find_in_the_stack(Overlay::template_editor)
    }

    pub(crate) fn template_editor_mut(&mut self) -> Option<&mut TemplateEditor> {
        self.find_in_the_stack_mut(Overlay::template_editor_mut)
    }

    pub(crate) fn export_dialog(&self) -> Option<&ExportDialog> {
        match &self.top {
            Overlay::Export(dialog) => Some(dialog),
            _ => None,
        }
    }

    pub(crate) fn code_viewer(&self) -> Option<&CodeViewer> {
        match &self.top {
            Overlay::CodeViewer(viewer) => Some(viewer),
            _ => None,
        }
    }

    pub(super) fn find_dialog(&self) -> Option<&FindReplace> {
        match &self.top {
            Overlay::FindReplace(dialog) => Some(dialog),
            _ => None,
        }
    }

    fn find_in_the_stack<Window>(
        &self,
        window_of: fn(&Overlay) -> Option<&Window>,
    ) -> Option<&Window> {
        window_of(&self.top).or_else(|| self.beneath.iter().find_map(window_of))
    }

    fn find_in_the_stack_mut<Window>(
        &mut self,
        window_of: fn(&mut Overlay) -> Option<&mut Window>,
    ) -> Option<&mut Window> {
        window_of(&mut self.top).or_else(|| self.beneath.iter_mut().find_map(window_of))
    }

    pub(super) fn check_invariants(&self) {
        self.check_the_stack_beneath_holds_real_dialogs();
        self.check_the_stack_beneath_is_empty_when_no_dialog_is_open();
        self.check_the_stack_holds_at_most_one_upload_dialog();
        self.check_the_stack_holds_at_most_one_template_editor();
        self.check_the_stack_holds_at_most_one_settings_window();
    }

    fn check_the_stack_beneath_holds_real_dialogs(&self) {
        for dialog in &self.beneath {
            debug_assert!(
                !matches!(dialog, Overlay::None),
                "the stack beneath never holds Overlay::None"
            );
        }
    }

    fn check_the_stack_beneath_is_empty_when_no_dialog_is_open(&self) {
        if !matches!(self.top, Overlay::None) {
            return;
        }
        debug_assert!(
            self.beneath.is_empty(),
            "no dialog stays stacked beneath Overlay::None"
        );
    }

    fn check_the_stack_holds_at_most_one_upload_dialog(&self) {
        debug_assert!(
            self.count_open_dialogs(|dialog| matches!(dialog, Overlay::UploadDialog(_))) <= 1,
            "the stack holds at most one upload dialog"
        );
    }

    fn check_the_stack_holds_at_most_one_template_editor(&self) {
        debug_assert!(
            self.count_open_dialogs(|dialog| matches!(dialog, Overlay::TemplateEditor(_))) <= 1,
            "the stack holds at most one template editor"
        );
    }

    fn check_the_stack_holds_at_most_one_settings_window(&self) {
        debug_assert!(
            self.count_open_dialogs(|dialog| matches!(dialog, Overlay::Settings(_))) <= 1,
            "the stack holds at most one settings window"
        );
    }

    pub(super) fn count_open_dialogs(&self, is_counted: fn(&Overlay) -> bool) -> usize {
        std::iter::once(&self.top)
            .chain(&self.beneath)
            .filter(|dialog| is_counted(dialog))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SettingsTab;
    use crate::state::tests::five_column_state;

    #[test]
    #[should_panic(expected = "the stack beneath never holds Overlay::None")]
    fn check_invariants_rejects_none_stacked_beneath_a_dialog() {
        let mut state = five_column_state(3);
        state.overlay.beneath.push(Overlay::None);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "no dialog stays stacked beneath Overlay::None")]
    fn check_invariants_rejects_a_dialog_left_stacked_beneath_none() {
        let mut state = five_column_state(3);
        state.overlay.beneath.push(Overlay::Shortcuts);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one upload dialog")]
    fn check_invariants_rejects_an_upload_dialog_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.open_upload_dialog();
        let first_dialog = std::mem::take(&mut state.overlay.top);
        state.open_upload_dialog();
        state.overlay.beneath.push(first_dialog);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one template editor")]
    fn check_invariants_rejects_a_template_editor_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.overlay.top = Overlay::TemplateEditor(Box::default());
        state
            .overlay
            .beneath
            .push(Overlay::TemplateEditor(Box::default()));

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one settings window")]
    fn check_invariants_rejects_a_settings_window_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.open_settings(SettingsTab::General);
        state
            .overlay
            .beneath
            .push(Overlay::Settings(Box::default()));

        state.check_invariants();
    }
}
