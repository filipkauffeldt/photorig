use photorig_core::Action;
use rune::Tx;

use super::marking::{AutoAdvance, Mark};
use super::paging::CursorMove;
use super::{MarkFilter, Overlay, SettingsTab, State, SwitcherStep, Turn, ViewMode, ZoomStep};
use crate::metadata::MarkEdit;
use crate::{ingest, upload};

const ROTATING_JOB_LABEL: &str = "Rotating photos";

impl State {
    pub(crate) fn apply(&mut self, action: Action, transaction: &mut Tx) -> bool {
        self.apply_advancing(action, AutoAdvance::FollowsSetting, transaction)
    }

    pub(crate) fn apply_advancing(
        &mut self,
        action: Action,
        advance: AutoAdvance,
        transaction: &mut Tx,
    ) -> bool {
        if !self.photos.has_photos() && needs_photos(action) {
            return false;
        }
        self.browsing.leave_the_cursor_to_the_user();
        if let Some(handled) = self.apply_to_the_crop_tool(action, advance, transaction) {
            return handled;
        }
        match self.apply_window_action(action, transaction) {
            Some(handled) => handled,
            None => self.apply_photo_action(action, advance, transaction),
        }
    }

    fn apply_window_action(&mut self, action: Action, transaction: &mut Tx) -> Option<bool> {
        match action {
            Action::TogglePanels if self.photos.has_photos() => {
                self.toggle_both_panels(transaction)
            }
            Action::TogglePanels | Action::ToggleLeftSidebar => self.toggle_sidebar(transaction),
            Action::ToggleMetadataSidebar => self.toggle_metadata_panel(transaction),
            Action::ToggleFullScreen => self.window.toggle_full_screen(transaction),
            Action::ShowTaggedOnly => {
                self.change_mark_filter(MarkFilter::toggle_tagged_only, transaction);
            }
            Action::ShowRatedOnly => {
                self.change_mark_filter(MarkFilter::toggle_rated_only, transaction);
            }
            Action::ClearFilters => self.switch_header_filters_off(transaction),
            Action::ShowShortcuts => self.overlay.top = Overlay::Shortcuts,
            Action::OpenSettings => self.open_settings(SettingsTab::General),
            Action::OpenKeymapEditor => self.open_settings(SettingsTab::Keyboard),
            Action::Search => self.browsing.open_search(),
            Action::FindReplace => return Some(self.open_find_replace(transaction)),
            Action::ShowCodeReplacements => return Some(self.open_code_replacements()),
            Action::OpenFolder => self.choose_folder(transaction),
            Action::RefreshFolder => self.refresh_folder(),
            Action::CloseFolder => self.close_open_folder(transaction),
            Action::SwitchFolder => self.open_folder_switcher(SwitcherStep::Forward, transaction),
            Action::SwitchFolderBack => {
                self.open_folder_switcher(SwitcherStep::Backward, transaction);
            }
            Action::ToggleAutoAdvance => self.toggle_auto_advance(),
            Action::ToggleShowCrop => self.toggle_show_crop(),
            Action::ToggleFocusPoint => self.toggle_show_focus_point(),
            Action::ToggleFocusPeaking => self.toggle_show_focus_peaking(),
            Action::ReverseSortOrder => self.toggle_reverse_sort(transaction),
            Action::CloseLoupe if self.browsing.search().is_open() => {
                self.close_search(transaction)
            }
            Action::Ingest => return Some(ingest::open_ingest(self)),
            Action::OpenUploadDialog | Action::UploadSelection => {
                return Some(upload::open_upload_dialog(self));
            }
            Action::UploadToDefaultDestination => {
                return Some(self.send_to_default_destination());
            }
            Action::ExportSelection => return Some(upload::open_export_dialog(self)),
            _ => return None,
        }
        Some(true)
    }

    fn apply_photo_action(
        &mut self,
        action: Action,
        advance: AutoAdvance,
        transaction: &mut Tx,
    ) -> bool {
        if let Some(handled) = self.undo_or_redo(action, transaction) {
            return handled;
        }
        if !self.photos.records().is_empty() && self.apply_metadata_action(action, transaction) {
            return true;
        }
        if let Some(target) = self.navigation_target(action) {
            self.go_to(action, target, CursorMove::Jump, transaction);
            return true;
        }
        if self.switch_view(action, transaction) {
            return true;
        }
        if self.browsing.focused_index().is_none() {
            return false;
        }
        if let Some(mark) = Mark::from_action(action) {
            self.mark(mark, advance, transaction);
            return true;
        }
        match action {
            Action::SelectAll => self.select_all(),
            Action::SelectNone => self.select_none(),
            Action::SelectTagged => self.select_tagged(),
            Action::RotateLeft => self.rotate_targets(Turn::CounterClockwise, transaction),
            Action::RotateRight => self.rotate_targets(Turn::Clockwise, transaction),
            Action::CopyCrop => self.copy_crop(),
            Action::PasteCrop => self.paste_crop(transaction),
            Action::OpenInEditor => self.open_in_editor(transaction),
            Action::PlayVoiceMemo => return self.play_voice_memo(),
            Action::DeleteSelection => return self.open_delete_confirmation(),
            Action::RenameSelection => return self.open_rename(),
            Action::ShiftCaptureTime => return self.open_shift_time(),
            Action::RevealSelection => {
                self.reveal_selected_in_file_manager(transaction);
                return true;
            }
            Action::CopySelectionToFolder => {
                self.choose_destination_for_copy(transaction);
                return true;
            }
            Action::MoveSelectionToFolder => {
                self.choose_destination_for_move(transaction);
                return true;
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn navigation_target(&self, action: Action) -> Option<usize> {
        if self.browsing.is_compare() {
            return match action {
                Action::NextImage | Action::NextPage | Action::SaveAndNextImage => {
                    self.browsing.neighbouring_pane(1)
                }
                Action::PrevImage | Action::PrevPage | Action::SaveAndPreviousImage => {
                    self.browsing.neighbouring_pane(-1)
                }
                _ => None,
            };
        }
        let position = self.browsing.order().position_of(self.browsing.cursor())?;
        let last = self.browsing.order().len() - 1;
        let columns = self.grid_layout().columns;
        let rows_away = |forward| {
            self.browsing
                .order()
                .photo_rows_away(self.browsing.cursor(), columns, forward)
                .or(Some(self.browsing.cursor()))
        };
        let in_grid = self.browsing.view_mode() == ViewMode::Grid;
        let target = match action {
            Action::NextRow if in_grid => return rows_away(true),
            Action::PrevRow if in_grid => return rows_away(false),
            Action::NextPage if in_grid => return self.page_target_in_grid(true),
            Action::PrevPage if in_grid => return self.page_target_in_grid(false),
            Action::NextImage | Action::NextPage | Action::SaveAndNextImage => {
                (position + 1).min(last)
            }
            Action::PrevImage | Action::PrevPage | Action::SaveAndPreviousImage => {
                position.saturating_sub(1)
            }
            Action::FirstImage => 0,
            Action::LastImage => last,
            _ => return None,
        };
        self.browsing.order().get(target)
    }

    fn switch_view(&mut self, action: Action, transaction: &mut Tx) -> bool {
        match (action, self.browsing.view_mode()) {
            (Action::OpenLoupe | Action::SingleView, ViewMode::Grid | ViewMode::Compare { .. }) => {
                self.open_single_view()
            }
            (
                Action::CloseLoupe | Action::GridView,
                ViewMode::Single { .. } | ViewMode::Compare { .. },
            ) => self.return_to_grid(transaction),
            (Action::CompareView, ViewMode::Grid | ViewMode::Single { .. }) => self.open_compare(),
            (Action::ZoomToggle, ViewMode::Single { .. } | ViewMode::Compare { .. }) => {
                self.toggle_zoom(transaction.scale())
            }
            (Action::ZoomFit, ViewMode::Single { .. } | ViewMode::Compare { .. }) => {
                self.zoom_to_fit()
            }
            (Action::ZoomActualSize, ViewMode::Single { .. } | ViewMode::Compare { .. }) => {
                self.zoom_to_actual_size(transaction.scale())
            }
            (Action::ZoomIn, ViewMode::Single { .. } | ViewMode::Compare { .. }) => {
                self.step_zoom(ZoomStep::In, transaction.scale())
            }
            (Action::ZoomOut, ViewMode::Single { .. } | ViewMode::Compare { .. }) => {
                self.step_zoom(ZoomStep::Out, transaction.scale())
            }
            (Action::ZoomIn, ViewMode::Grid) => self.step_thumbnail_size(ZoomStep::In, transaction),
            (Action::ZoomOut, ViewMode::Grid) => {
                self.step_thumbnail_size(ZoomStep::Out, transaction)
            }
            _ => return false,
        }
        true
    }

    fn select_all(&mut self) {
        let everything = self.browsing.order().visible().to_vec();
        self.select_several(everything);
    }

    fn select_none(&mut self) {
        let mut selection = self.browsing.selection().clone();
        selection.clear();
        self.save_open_field_and_adopt(self.browsing.cursor(), selection);
    }

    fn select_tagged(&mut self) {
        let tagged = self
            .browsing
            .order()
            .visible()
            .iter()
            .copied()
            .filter(|&index| self.photos.records()[index].tagged)
            .collect();
        self.select_several(tagged);
    }

    fn rotate_targets(&mut self, turn: Turn, transaction: &mut Tx) {
        let targets = self.browsing.action_targets();
        self.apply_once_opened(
            targets,
            ROTATING_JOB_LABEL,
            transaction,
            move |state, targets, _| {
                state.rotate_opened(&targets, turn);
            },
        );
    }

    fn rotate_opened(&mut self, targets: &[usize], turn: Turn) {
        // A video has no picture here to turn.
        let pictures: Vec<usize> = (targets.iter().copied())
            .filter(|&index| !self.photos.is_video(index))
            .collect();
        for &index in &pictures {
            self.photos.read_camera_orientation_if_unknown(index);
            self.photos.rotate(index, turn);
        }
        self.save_marks_of(&pictures, |_, shown| {
            MarkEdit::Orientation(shown.orientation)
        });
    }
}

fn needs_photos(action: Action) -> bool {
    matches!(
        action,
        Action::Search
            | Action::FindReplace
            | Action::OpenLoupe
            | Action::SingleView
            | Action::CompareView
            | Action::ZoomIn
            | Action::ZoomOut
            | Action::ToggleAutoAdvance
            | Action::ToggleMetadataSidebar
    )
}

#[cfg(test)]
mod tests {
    use photorig_core::{ColorLabel, Rating};

    use super::*;
    use crate::state::tests::five_column_state;

    fn apply(state: &mut State, action: Action) -> bool {
        state.apply(action, &mut Tx::default())
    }

    #[test]
    fn row_moves_stop_at_the_edges() {
        let mut state = five_column_state(12);

        apply(&mut state, Action::PrevRow);
        assert_eq!(state.browsing.cursor(), 0);
        apply(&mut state, Action::NextRow);
        apply(&mut state, Action::NextRow);
        apply(&mut state, Action::NextRow);
        assert_eq!(state.browsing.cursor(), 10);
        apply(&mut state, Action::LastImage);
        apply(&mut state, Action::NextImage);
        assert_eq!(state.browsing.cursor(), 11);
    }

    #[test]
    fn culling_marks_only_the_selected_photo() {
        let mut state = five_column_state(3);
        state.select(1);

        apply(&mut state, Action::ToggleTag);
        apply(&mut state, Action::Rate4);
        apply(&mut state, Action::LabelRed);

        let record = &state.photos.records()[1];
        assert_eq!(
            (record.tagged, record.rating, record.label),
            (true, Rating::new(4).unwrap(), Some(ColorLabel::Red))
        );
        assert!(!state.photos.records()[0].tagged);
    }

    #[test]
    fn setting_the_same_label_again_removes_it() {
        let mut state = five_column_state(1);

        apply(&mut state, Action::LabelRed);
        apply(&mut state, Action::LabelRed);

        assert_eq!(state.photos.records()[0].label, None);
    }

    #[test]
    fn marks_the_focused_photo_when_nothing_is_selected() {
        let mut state = five_column_state(3);
        state.select(1);

        apply(&mut state, Action::SelectNone);
        apply(&mut state, Action::Rate2);

        assert_eq!(state.photos.records()[1].rating, Rating::new(2).unwrap());
        assert_eq!(state.browsing.selection().len(), 0);
    }

    #[test]
    fn auto_advance_moves_on_after_marking_one_photo_only() {
        let mut state = five_column_state(4);
        apply(&mut state, Action::ToggleAutoAdvance);

        apply(&mut state, Action::ToggleTag);
        assert_eq!(state.browsing.cursor(), 1);
        apply(&mut state, Action::SelectAll);
        apply(&mut state, Action::Rate1);

        assert_eq!(state.browsing.cursor(), 1);
        assert!(state.photos.records()[0].tagged && !state.photos.records()[1].tagged);
    }

    #[test]
    fn switches_views_and_hides_panels() {
        let mut state = five_column_state(3);

        apply(&mut state, Action::SingleView);
        apply(&mut state, Action::TogglePanels);

        assert_eq!(
            state.browsing.view_mode(),
            ViewMode::Single { zoomed: false }
        );
        assert!(!state.window.panels.sidebar && !state.window.panels.metadata);
        apply(&mut state, Action::GridView);
        assert_eq!(state.browsing.view_mode(), ViewMode::Grid);
    }

    #[test]
    fn leaves_actions_that_mean_nothing_here_unhandled() {
        let mut state = five_column_state(3);

        assert!(!apply(&mut state, Action::ZoomToggle));
        assert!(!apply(&mut state, Action::CloseLoupe));
        assert!(!apply(&mut state, Action::PlayVoiceMemo));
    }
}
