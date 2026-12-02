use cull_core::{Action, ColorLabel, ImageRecord, Rating};
use rune::Tx;

use super::{State, ViewMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    ToggleTag,
    Rate(Rating),
    ToggleLabel(ColorLabel),
    ClearLabel,
}

impl Mark {
    pub(super) fn from_action(action: Action) -> Option<Self> {
        let mark = match action {
            Action::ToggleTag => Self::ToggleTag,
            Action::Rate0 => Self::Rate(Rating(0)),
            Action::Rate1 => Self::Rate(Rating(1)),
            Action::Rate2 => Self::Rate(Rating(2)),
            Action::Rate3 => Self::Rate(Rating(3)),
            Action::Rate4 => Self::Rate(Rating(4)),
            Action::Rate5 => Self::Rate(Rating(5)),
            Action::LabelRed => Self::ToggleLabel(ColorLabel::Red),
            Action::LabelYellow => Self::ToggleLabel(ColorLabel::Yellow),
            Action::LabelGreen => Self::ToggleLabel(ColorLabel::Green),
            Action::LabelBlue => Self::ToggleLabel(ColorLabel::Blue),
            Action::LabelPurple => Self::ToggleLabel(ColorLabel::Purple),
            Action::LabelClear => Self::ClearLabel,
            _ => return None,
        };
        Some(mark)
    }
}

fn apply_to_each(records: &mut [ImageRecord], targets: &[usize], mark: Mark) {
    let all_tagged = targets.iter().all(|&index| records[index].tagged);
    let all_share_label = |label| {
        targets
            .iter()
            .all(|&index| records[index].label == Some(label))
    };
    let label = match mark {
        Mark::ToggleLabel(label) => (!all_share_label(label)).then_some(label),
        _ => None,
    };
    for &index in targets {
        let record = &mut records[index];
        match mark {
            Mark::ToggleTag => record.tagged = !all_tagged,
            Mark::Rate(rating) => record.rating = rating,
            Mark::ToggleLabel(_) | Mark::ClearLabel => record.label = label,
        }
    }
}

impl State {
    pub(crate) fn action_targets(&self) -> Vec<usize> {
        let selected = self.selection.in_order(&self.order);
        let acts_on_cursor = self.view_mode == ViewMode::Compare || selected.is_empty();
        match acts_on_cursor {
            true => self.focused_index().into_iter().collect(),
            false => selected,
        }
    }

    pub(crate) fn mark(&mut self, mark: Mark, transaction: &mut Tx) {
        let targets = self.action_targets();
        for &index in &targets {
            self.open_metadata(index);
        }
        let advance_to = self.auto_advance_target(&targets);
        apply_to_each(&mut self.records, &targets, mark);
        for &index in &targets {
            self.save_marks_of(index);
        }
        self.refresh_counts();
        if mark == Mark::ToggleTag {
            self.auto_send_newly_tagged(&targets);
        }
        if let Some(next) = advance_to {
            self.move_cursor(next, transaction);
        }
        self.refilter_after_marking(transaction);
    }

    fn refilter_after_marking(&mut self, transaction: &mut Tx) {
        match self.filter.filters_marks() {
            true => self.refresh_order(transaction),
            false if self.view_mode == ViewMode::Grid => self.reveal_cursor_in_grid(transaction),
            false => {}
        }
    }

    fn auto_advance_target(&self, targets: &[usize]) -> Option<usize> {
        let marks_one_photo = targets == [self.cursor];
        let advances = self.settings.general.auto_advance
            && marks_one_photo
            && self.view_mode != ViewMode::Compare;
        if !advances {
            return None;
        }
        let position = self.order.position_of(self.cursor)?;
        self.order.get(position + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::record_named;

    fn three_records() -> Vec<ImageRecord> {
        ["a", "b", "c"].map(record_named).to_vec()
    }

    #[test]
    fn tags_every_target_unless_all_are_already_tagged() {
        let mut records = three_records();
        records[0].tagged = true;

        apply_to_each(&mut records, &[0, 1], Mark::ToggleTag);
        assert!(records[0].tagged && records[1].tagged && !records[2].tagged);
        apply_to_each(&mut records, &[0, 1], Mark::ToggleTag);
        assert!(!records[0].tagged && !records[1].tagged);
    }

    #[test]
    fn removes_a_label_only_when_every_target_has_it() {
        let mut records = three_records();
        records[0].label = Some(ColorLabel::Red);
        let red = Mark::ToggleLabel(ColorLabel::Red);

        apply_to_each(&mut records, &[0, 1], red);
        assert_eq!(records[1].label, Some(ColorLabel::Red));
        apply_to_each(&mut records, &[0, 1], red);
        assert_eq!((records[0].label, records[1].label), (None, None));
    }
}
