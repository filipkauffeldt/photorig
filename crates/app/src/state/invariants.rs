use super::{Overlay, Placeholder, State};

impl State {
    pub(crate) fn check_invariants(&self) {
        if !cfg!(debug_assertions) {
            return;
        }
        self.check_the_order_lists_listed_photos_once();
        self.check_the_cursor_points_at_a_listed_photo();
        self.check_the_selection_holds_visible_photos();
        self.check_single_view_focuses_a_visible_photo();
        self.check_compare_panes_hold_listed_photos();
        self.check_compare_view_shows_visible_photos();
        self.check_placeholders_point_at_listed_photos();
        self.check_orientations_point_at_listed_photos();
        self.check_awaited_capture_facts_stay_within_the_photos();
        self.check_the_folder_switcher_points_at_one_of_its_cards();
        self.check_library_counts_stay_within_the_photo_count();
        self.check_the_stack_beneath_holds_real_dialogs();
        self.check_the_stack_beneath_is_empty_when_no_dialog_is_open();
        self.check_the_stack_holds_at_most_one_upload_dialog();
        self.check_the_stack_holds_at_most_one_template_editor();
        self.check_no_template_edit_is_set_aside_while_the_editor_is_open();
        self.check_the_stack_holds_at_most_one_settings_window();
        self.check_no_closed_trust_review_is_remembered_while_settings_is_open();
    }

    fn check_the_order_lists_listed_photos_once(&self) {
        self.check_each_photo_is_listed_and_appears_once(self.order.visible());
        self.check_each_photo_is_listed_and_appears_once(self.order.grid());
    }

    fn check_each_photo_is_listed_and_appears_once(&self, photos: &[usize]) {
        let mut listed = vec![false; self.photos.records.len()];
        for &photo in photos {
            debug_assert!(
                photo < self.photos.records.len(),
                "every photo in the order is a listed photo"
            );
            debug_assert!(!listed[photo], "the order lists each photo at most once");
            listed[photo] = true;
        }
    }

    fn check_the_cursor_points_at_a_listed_photo(&self) {
        debug_assert!(
            self.cursor < self.photos.records.len()
                || (self.photos.records.is_empty() && self.cursor == 0),
            "the cursor is a listed photo index, or zero in an empty library"
        );
    }

    fn check_the_selection_holds_visible_photos(&self) {
        for member in self.selection.members() {
            debug_assert!(
                member < self.photos.records.len(),
                "every selected photo is a listed photo"
            );
            debug_assert!(
                self.order.contains(member),
                "every selected photo is visible in the current order"
            );
        }
        debug_assert!(
            self.selection.anchor() < self.photos.records.len()
                || (self.photos.records.is_empty() && self.selection.anchor() == 0),
            "the selection anchor is a listed photo index, or zero in an empty library"
        );
    }

    fn check_single_view_focuses_a_visible_photo(&self) {
        if !self.is_single_view() {
            return;
        }
        debug_assert!(
            self.focused_index().is_some(),
            "single view always focuses a photo visible in the current order"
        );
    }

    fn check_compare_panes_hold_listed_photos(&self) {
        for (pane, &photo) in self.compare_panes.iter().enumerate() {
            debug_assert!(
                photo < self.photos.records.len(),
                "every compare pane holds a listed photo"
            );
            debug_assert!(
                !self.compare_panes[..pane].contains(&photo),
                "compare view shows each photo in at most one pane"
            );
        }
    }

    fn check_compare_view_shows_visible_photos(&self) {
        if !self.is_compare() {
            return;
        }
        debug_assert!(
            !self.compare_panes.is_empty(),
            "compare view always shows at least one pane"
        );
        for &photo in &self.compare_panes {
            debug_assert!(
                self.order.contains(photo),
                "every compare pane shows a photo visible in the current order"
            );
        }
    }

    fn check_placeholders_point_at_listed_photos(&self) {
        let mut withdrawn = 0;
        for (photo, placeholder) in self.photos.placeholders.entries() {
            debug_assert!(
                photo < self.photos.records.len(),
                "every placeholder holds a listed photo"
            );
            withdrawn += usize::from(placeholder == Placeholder::Withdrawn);
        }
        debug_assert!(
            withdrawn == self.photos.placeholders.withdrawn_count(),
            "the withdrawn count matches the withdrawn placeholders"
        );
    }

    fn check_orientations_point_at_listed_photos(&self) {
        for &photo in self.photos.orientations.keys() {
            debug_assert!(
                photo < self.photos.records.len(),
                "every rotated photo index is a listed photo"
            );
        }
    }

    fn check_awaited_capture_facts_stay_within_the_photos(&self) {
        debug_assert!(
            self.photos.facts_awaited <= self.photos.records.len(),
            "awaited capture facts never outnumber the photos"
        );
    }

    fn check_the_folder_switcher_points_at_one_of_its_cards(&self) {
        if !matches!(self.overlay, Overlay::FolderSwitcher) {
            return;
        }
        debug_assert!(
            !self.folder_switcher.cards.is_empty(),
            "the folder switcher always offers at least one view"
        );
        debug_assert!(
            self.folder_switcher.selected < self.folder_switcher.cards.len(),
            "the folder switcher highlights one of its cards"
        );
    }

    fn check_library_counts_stay_within_the_photo_count(&self) {
        debug_assert!(
            self.photos.counts.in_scope <= self.photos.photo_count(),
            "the in-scope count never exceeds the photo count"
        );
        debug_assert!(
            self.photos.counts.tagged_in_scope <= self.photos.counts.in_scope,
            "the tagged-in-scope count never exceeds the in-scope count"
        );
        debug_assert!(
            self.photos.counts.by_stars.iter().sum::<usize>() == self.photos.counts.in_scope,
            "the star counts add up to the in-scope count"
        );
        debug_assert!(
            self.photos.counts.by_label.iter().sum::<usize>() == self.photos.counts.in_scope,
            "the label counts add up to the in-scope count"
        );
        debug_assert!(
            self.photos.counts.by_saved_filter.len() == self.settings.saved_filters.len(),
            "every saved filter has its own count"
        );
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
        if !matches!(self.overlay, Overlay::None) {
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

    fn check_no_template_edit_is_set_aside_while_the_editor_is_open(&self) {
        if self.template_editor().is_none() {
            return;
        }
        debug_assert!(
            self.unsaved_template_edit.is_none(),
            "an open template editor holds the only unsaved edit"
        );
    }

    fn check_the_stack_holds_at_most_one_settings_window(&self) {
        debug_assert!(
            self.count_open_dialogs(|dialog| matches!(dialog, Overlay::Settings(_))) <= 1,
            "the stack holds at most one settings window"
        );
    }

    fn check_no_closed_trust_review_is_remembered_while_settings_is_open(&self) {
        if self.settings_window().is_none() {
            return;
        }
        debug_assert!(
            !self.remembers_a_closed_trust_review(),
            "an open settings window holds the only trust review"
        );
    }

    fn count_open_dialogs(&self, is_counted: fn(&Overlay) -> bool) -> usize {
        std::iter::once(&self.overlay)
            .chain(&self.beneath)
            .filter(|dialog| is_counted(dialog))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::Orientation;
    use rune::Tx;

    use super::*;
    use crate::saved_filters::SavedFilter;
    use crate::state::tests::five_column_state;
    use crate::state::{
        ConnectionTest, Filter, MarkFilter, Order, Placeholders, Selection, SettingsTab,
        SwitcherStep, ViewMode,
    };

    #[test]
    fn check_invariants_accepts_a_freshly_built_state() {
        let state = five_column_state(3);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every photo in the order is a listed photo")]
    fn check_invariants_rejects_an_order_of_photos_that_are_no_longer_listed() {
        let mut state = five_column_state(3);
        state.photos.records.clear();

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the order lists each photo at most once")]
    fn check_invariants_rejects_an_order_that_lists_a_photo_twice() {
        let mut state = five_column_state(3);
        state.order = Order::showing(vec![1, 1], state.photos.records.len());

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the cursor is a listed photo index")]
    fn check_invariants_rejects_a_cursor_beyond_the_last_photo() {
        let mut state = five_column_state(3);
        state.cursor = 999;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every selected photo is a listed photo")]
    fn check_invariants_rejects_a_selection_of_an_unlisted_photo() {
        let mut state = five_column_state(3);
        state.selection = Selection::of_members_and_anchor([9], 9);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every selected photo is visible in the current order")]
    fn check_invariants_rejects_a_selection_of_a_photo_the_order_does_not_show() {
        let mut state = five_column_state(3);
        state.change_mark_filter(MarkFilter::toggle_tagged_only, &mut Tx::default());
        state.selection = Selection::of_members_and_anchor([0], 0);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the selection anchor is a listed photo index")]
    fn check_invariants_rejects_a_selection_anchor_beyond_the_last_photo() {
        let mut state = five_column_state(3);
        state.selection = Selection::of_members_and_anchor(Vec::new(), 999);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "single view always focuses a photo visible in the current order")]
    fn check_invariants_rejects_single_view_without_a_visible_photo() {
        let mut state = five_column_state(3);
        state.cursor = 2;
        state.view_mode = ViewMode::Single { zoomed: false };
        state.selection = Selection::default();
        state.order = Order::showing(vec![0, 1], state.photos.records.len());

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every compare pane holds a listed photo")]
    fn check_invariants_rejects_a_compare_pane_holding_an_unlisted_photo() {
        let mut state = five_column_state(3);
        state.compare_panes = vec![9];

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "compare view shows each photo in at most one pane")]
    fn check_invariants_rejects_compare_view_showing_one_photo_twice() {
        let mut state = five_column_state(3);
        state.compare_panes = vec![1, 1];

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "compare view always shows at least one pane")]
    fn check_invariants_rejects_compare_view_without_any_pane() {
        let mut state = five_column_state(3);
        state.view_mode = ViewMode::Compare { zoomed: false };
        state.compare_panes = Vec::new();

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every compare pane shows a photo visible in the current order")]
    fn check_invariants_rejects_a_compare_pane_the_order_does_not_show() {
        let mut state = five_column_state(3);
        state.view_mode = ViewMode::Compare { zoomed: false };
        state.order = Order::showing(vec![0, 1], state.photos.records.len());
        state.compare_panes = vec![2];

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every placeholder holds a listed photo")]
    fn check_invariants_rejects_a_placeholder_holding_an_unlisted_photo() {
        let mut state = five_column_state(3);
        state.photos.placeholders.set(9, Placeholder::Copying);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the withdrawn count matches the withdrawn placeholders")]
    fn check_invariants_rejects_a_withdrawn_count_without_matching_placeholders() {
        let mut state = five_column_state(3);
        state.photos.placeholders = Placeholders::with_withdrawn_count(2);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every rotated photo index is a listed photo")]
    fn check_invariants_rejects_a_rotation_pointing_at_an_unlisted_photo() {
        let mut state = five_column_state(3);
        state.photos.orientations.insert(9, Orientation::Rotate90);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "awaited capture facts never outnumber the photos")]
    fn check_invariants_rejects_more_awaited_capture_facts_than_photos() {
        let mut state = five_column_state(3);
        state.photos.facts_awaited = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the folder switcher always offers at least one view")]
    fn check_invariants_rejects_an_open_folder_switcher_without_any_card() {
        let mut state = five_column_state(3);
        state.overlay = Overlay::FolderSwitcher;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the folder switcher highlights one of its cards")]
    fn check_invariants_rejects_a_folder_switcher_highlight_beyond_its_cards() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let mut state = five_column_state(1);
        state.view_only(first.path(), &mut Tx::default());
        state.view_only(second.path(), &mut Tx::default());
        state.open_folder_switcher(SwitcherStep::Forward, &mut Tx::default());
        state.folder_switcher.selected = state.folder_switcher.cards.len() + 1;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the in-scope count never exceeds the photo count")]
    fn check_invariants_rejects_an_in_scope_count_beyond_the_photo_count() {
        let mut state = five_column_state(3);
        state.photos.counts.in_scope = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the tagged-in-scope count never exceeds the in-scope count")]
    fn check_invariants_rejects_a_tagged_count_beyond_the_in_scope_count() {
        let mut state = five_column_state(3);
        state.photos.counts.tagged_in_scope = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the star counts add up to the in-scope count")]
    fn check_invariants_rejects_star_counts_that_do_not_add_up_to_the_in_scope_count() {
        let mut state = five_column_state(3);
        state.photos.counts.by_stars[0] = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the label counts add up to the in-scope count")]
    fn check_invariants_rejects_label_counts_that_do_not_add_up_to_the_in_scope_count() {
        let mut state = five_column_state(3);
        state.photos.counts.by_label[0] = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every saved filter has its own count")]
    fn check_invariants_rejects_saved_filter_counts_out_of_step_with_the_saved_filters() {
        let mut state = five_column_state(3);
        state.settings.saved_filters.push(SavedFilter::from_filter(
            "D5".to_owned(),
            &Filter::default(),
        ));

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack beneath never holds Overlay::None")]
    fn check_invariants_rejects_none_stacked_beneath_a_dialog() {
        let mut state = five_column_state(3);
        state.beneath.push(Overlay::None);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "no dialog stays stacked beneath Overlay::None")]
    fn check_invariants_rejects_a_dialog_left_stacked_beneath_none() {
        let mut state = five_column_state(3);
        state.beneath.push(Overlay::Shortcuts);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one upload dialog")]
    fn check_invariants_rejects_an_upload_dialog_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.open_upload_dialog();
        let first_dialog = std::mem::take(&mut state.overlay);
        state.open_upload_dialog();
        state.beneath.push(first_dialog);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one template editor")]
    fn check_invariants_rejects_a_template_editor_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.overlay = Overlay::TemplateEditor(Box::default());
        state.beneath.push(Overlay::TemplateEditor(Box::default()));

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "an open template editor holds the only unsaved edit")]
    fn check_invariants_rejects_an_edit_set_aside_while_the_template_editor_is_open() {
        let mut state = five_column_state(3);
        state.overlay = Overlay::TemplateEditor(Box::default());
        state.unsaved_template_edit = Some(Box::default());

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one settings window")]
    fn check_invariants_rejects_a_settings_window_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.open_settings(SettingsTab::General);
        state.beneath.push(Overlay::Settings(Box::default()));

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "an open settings window holds the only trust review")]
    fn check_invariants_rejects_a_closed_review_kept_while_settings_is_open() {
        let mut state = five_column_state(3);
        state.open_settings(SettingsTab::Upload);
        state.start_new_preset();
        let draft = state.preset_draft_mut().unwrap();
        draft.original_name = Some("agency".to_owned());
        draft.test = ConnectionTest::Running;
        state.close_every_dialog();
        state.overlay = Overlay::Settings(Box::default());

        state.check_invariants();
    }
}
