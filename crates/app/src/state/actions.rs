use cull_core::{Action, ColorLabel, Rating};
use rune::Tx;

use super::{State, ViewMode};

impl State {
    pub(crate) fn apply(&mut self, action: Action, transaction: &mut Tx) -> bool {
        if action == Action::TogglePanels {
            self.panels_visible = !self.panels_visible;
            return true;
        }
        if self.records.is_empty() {
            return false;
        }
        if let Some(target) = self.navigation_target(action) {
            self.move_cursor(target, transaction);
            return true;
        }
        self.switch_view(action, transaction)
            || self.mark_current_image(action)
            || self.apply_metadata_action(action, transaction)
    }

    fn navigation_target(&self, action: Action) -> Option<usize> {
        let columns = self.grid_layout().columns;
        let cursor = self.cursor;
        let last = self.image_count() - 1;
        let in_grid = self.view_mode == ViewMode::Grid;
        match action {
            Action::NextImage => Some((cursor + 1).min(last)),
            Action::PrevImage => Some(cursor.saturating_sub(1)),
            Action::NextRow if in_grid && cursor + columns <= last => Some(cursor + columns),
            Action::PrevRow if in_grid && cursor >= columns => Some(cursor - columns),
            Action::NextRow | Action::PrevRow if in_grid => Some(cursor),
            Action::FirstImage => Some(0),
            Action::LastImage => Some(last),
            _ => None,
        }
    }

    pub(super) fn move_cursor(&mut self, target: usize, transaction: &mut Tx) {
        self.select(target);
        if self.view_mode == ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
    }

    fn switch_view(&mut self, action: Action, transaction: &mut Tx) -> bool {
        match (action, self.view_mode) {
            (Action::OpenLoupe | Action::SingleView, ViewMode::Grid) => self.open_single_view(),
            (Action::CloseLoupe | Action::GridView, ViewMode::Single { .. }) => {
                self.return_to_grid(transaction)
            }
            (Action::ZoomToggle, ViewMode::Single { zoomed }) => {
                self.set_zoom(!zoomed, transaction)
            }
            _ => return false,
        }
        true
    }

    fn mark_current_image(&mut self, action: Action) -> bool {
        if !is_mark(action) {
            return false;
        }
        self.open_metadata(self.cursor);
        let Some(record) = self.records.get_mut(self.cursor) else {
            return false;
        };
        match action {
            Action::ToggleTag => record.tagged = !record.tagged,
            Action::Rate0 => record.rating = Rating(0),
            Action::Rate1 => record.rating = Rating(1),
            Action::Rate2 => record.rating = Rating(2),
            Action::Rate3 => record.rating = Rating(3),
            Action::Rate4 => record.rating = Rating(4),
            Action::Rate5 => record.rating = Rating(5),
            Action::LabelRed => toggle_label(&mut record.label, ColorLabel::Red),
            Action::LabelYellow => toggle_label(&mut record.label, ColorLabel::Yellow),
            Action::LabelGreen => toggle_label(&mut record.label, ColorLabel::Green),
            Action::LabelBlue => toggle_label(&mut record.label, ColorLabel::Blue),
            Action::LabelPurple => toggle_label(&mut record.label, ColorLabel::Purple),
            Action::LabelClear => record.label = None,
            _ => return false,
        }
        self.save_marks_of(self.cursor);
        true
    }
}

fn is_mark(action: Action) -> bool {
    use Action::*;
    matches!(
        action,
        ToggleTag
            | Rate0
            | Rate1
            | Rate2
            | Rate3
            | Rate4
            | Rate5
            | LabelRed
            | LabelYellow
            | LabelGreen
            | LabelBlue
            | LabelPurple
            | LabelClear
    )
}

fn toggle_label(label: &mut Option<ColorLabel>, chosen: ColorLabel) {
    *label = (*label != Some(chosen)).then_some(chosen);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::five_column_state;

    fn apply(state: &mut State, action: Action) -> bool {
        state.apply(action, &mut Tx::default())
    }

    #[test]
    fn row_moves_stop_at_the_edges() {
        let mut state = five_column_state(12);

        apply(&mut state, Action::PrevRow);
        assert_eq!(state.cursor, 0);
        apply(&mut state, Action::NextRow);
        apply(&mut state, Action::NextRow);
        apply(&mut state, Action::NextRow);
        assert_eq!(state.cursor, 10);
        apply(&mut state, Action::LastImage);
        apply(&mut state, Action::NextImage);
        assert_eq!(state.cursor, 11);
    }

    #[test]
    fn culling_marks_only_the_current_image() {
        let mut state = five_column_state(3);
        state.select(1);

        apply(&mut state, Action::ToggleTag);
        apply(&mut state, Action::Rate4);
        apply(&mut state, Action::LabelRed);

        let record = &state.records[1];
        assert_eq!(
            (record.tagged, record.rating, record.label),
            (true, Rating(4), Some(ColorLabel::Red))
        );
        assert!(!state.records[0].tagged);
    }

    #[test]
    fn setting_the_same_label_again_removes_it() {
        let mut state = five_column_state(1);

        apply(&mut state, Action::LabelRed);
        apply(&mut state, Action::LabelRed);

        assert_eq!(state.records[0].label, None);
    }

    #[test]
    fn switches_views_and_hides_panels() {
        let mut state = five_column_state(3);

        apply(&mut state, Action::SingleView);
        apply(&mut state, Action::TogglePanels);

        assert_eq!(state.view_mode, ViewMode::Single { zoomed: false });
        assert!(!state.panels_visible);
        apply(&mut state, Action::GridView);
        assert_eq!(state.view_mode, ViewMode::Grid);
    }

    #[test]
    fn leaves_actions_that_mean_nothing_here_unhandled() {
        let mut state = five_column_state(3);

        assert!(!apply(&mut state, Action::ZoomToggle));
        assert!(!apply(&mut state, Action::CloseLoupe));
        assert!(!apply(&mut state, Action::Ingest));
    }
}
