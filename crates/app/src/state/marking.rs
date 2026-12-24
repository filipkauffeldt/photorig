use photorig_core::{Action, ColorLabel, ImageRecord, Rating};
use rune::Tx;

use super::{State, ViewMode};
use crate::metadata::{MarkEdit, Marks};
use crate::settings::SortOrder;

const MARKING_JOB_LABEL: &str = "Marking photos";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    ToggleTag,
    Tag,
    Rate(Rating),
    ToggleReject,
    ToggleLabel(ColorLabel),
    Label(ColorLabel),
    ClearLabel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoAdvance {
    FollowsSetting,
    Suppressed,
}

impl Mark {
    fn moves_photos_in(self, sort: SortOrder) -> bool {
        match sort {
            SortOrder::Rating => matches!(self, Self::Rate(_) | Self::ToggleReject),
            SortOrder::Label => self.changes_the_label(),
            SortOrder::Tagged => matches!(self, Self::ToggleTag | Self::Tag),
            SortOrder::CaptureTime | SortOrder::Filename => false,
        }
    }

    fn changes_the_label(self) -> bool {
        matches!(
            self,
            Self::ToggleLabel(_) | Self::Label(_) | Self::ClearLabel
        )
    }

    fn edit_of(self, shown: Marks) -> MarkEdit {
        match self {
            Self::ToggleTag | Self::Tag => MarkEdit::Tagged(shown.tagged),
            Self::Rate(_) | Self::ToggleReject => MarkEdit::Rating(shown.rating),
            Self::ToggleLabel(_) | Self::Label(_) | Self::ClearLabel => {
                MarkEdit::Label(shown.label)
            }
        }
    }

    pub(super) fn from_action(action: Action) -> Option<Self> {
        let mark = match action {
            Action::ToggleTag => Self::ToggleTag,
            Action::Rate0 => Self::Rate(Rating::new(0)?),
            Action::Rate1 => Self::Rate(Rating::new(1)?),
            Action::Rate2 => Self::Rate(Rating::new(2)?),
            Action::Rate3 => Self::Rate(Rating::new(3)?),
            Action::Rate4 => Self::Rate(Rating::new(4)?),
            Action::Rate5 => Self::Rate(Rating::new(5)?),
            Action::ToggleReject => Self::ToggleReject,
            Action::LabelRed => Self::ToggleLabel(ColorLabel::Red),
            Action::LabelYellow => Self::ToggleLabel(ColorLabel::Yellow),
            Action::LabelGreen => Self::ToggleLabel(ColorLabel::Green),
            Action::LabelBlue => Self::ToggleLabel(ColorLabel::Blue),
            Action::LabelPurple => Self::ToggleLabel(ColorLabel::Purple),
            Action::LabelClear => Self::ClearLabel,
            Action::SetTag => Self::Tag,
            Action::SetLabelRed => Self::Label(ColorLabel::Red),
            Action::SetLabelYellow => Self::Label(ColorLabel::Yellow),
            Action::SetLabelGreen => Self::Label(ColorLabel::Green),
            Action::SetLabelBlue => Self::Label(ColorLabel::Blue),
            Action::SetLabelPurple => Self::Label(ColorLabel::Purple),
            _ => return None,
        };
        Some(mark)
    }
}

pub(super) fn apply_to_each(records: &mut [ImageRecord], targets: &[usize], mark: Mark) {
    let all_tagged = targets.iter().all(|&index| records[index].tagged);
    let all_rejected = targets
        .iter()
        .all(|&index| records[index].rating.is_rejected());
    let all_share_label = |label| {
        targets
            .iter()
            .all(|&index| records[index].label == Some(label))
    };
    let label = match mark {
        Mark::ToggleLabel(label) => (!all_share_label(label)).then_some(label),
        Mark::Label(label) => Some(label),
        _ => None,
    };
    for &index in targets {
        let record = &mut records[index];
        match mark {
            Mark::ToggleTag => record.tagged = !all_tagged,
            Mark::Tag => record.tagged = true,
            Mark::Rate(rating) => record.rating = rating,
            Mark::ToggleReject if all_rejected => record.rating = Rating::default(),
            Mark::ToggleReject => record.rating = Rating::REJECTED,
            Mark::ToggleLabel(_) | Mark::Label(_) | Mark::ClearLabel => record.label = label,
        }
    }
}

impl State {
    pub(crate) fn mark(&mut self, mark: Mark, advance: AutoAdvance, transaction: &mut Tx) {
        let targets = self.browsing.action_targets();
        self.apply_once_opened(
            targets,
            MARKING_JOB_LABEL,
            transaction,
            move |state, targets, transaction| {
                state.mark_opened(&targets, mark, advance, transaction);
            },
        );
    }

    fn mark_opened(
        &mut self,
        targets: &[usize],
        mark: Mark,
        advance: AutoAdvance,
        transaction: &mut Tx,
    ) {
        let advance_to = match advance {
            AutoAdvance::FollowsSetting => self.auto_advance_target(targets),
            AutoAdvance::Suppressed => None,
        };
        let tags_photos = matches!(mark, Mark::ToggleTag | Mark::Tag)
            && targets
                .iter()
                .any(|&index| !self.photos.records()[index].tagged);
        self.photos.mark(targets, mark);
        self.save_marks_of(targets, |_, shown| mark.edit_of(shown));
        self.refresh_counts();
        if tags_photos {
            self.auto_send_newly_tagged(targets);
        }
        if let Some(next) = advance_to {
            self.move_cursor(next, transaction);
        }
        self.reorder_after_marking(mark, transaction);
    }

    fn reorder_after_marking(&mut self, mark: Mark, transaction: &mut Tx) {
        let moves_photos = mark.moves_photos_in(self.settings.general.sort);
        match self.browsing.filter().filters_marks() || moves_photos {
            true => self.refresh_order(transaction),
            false if self.browsing.view_mode() == ViewMode::Grid => {
                self.reveal_cursor_in_grid(transaction)
            }
            false => {}
        }
    }

    fn auto_advance_target(&self, targets: &[usize]) -> Option<usize> {
        let marks_one_photo = targets == [self.browsing.cursor()];
        let advances =
            self.settings.general.auto_advance && marks_one_photo && !self.browsing.is_compare();
        if !advances {
            return None;
        }
        let position = self.browsing.order().position_of(self.browsing.cursor())?;
        self.browsing.order().get(position + 1)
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
    fn setting_a_tag_or_label_keeps_it_on_targets_that_already_have_it() {
        let mut records = three_records();
        records[0].tagged = true;
        records[0].label = Some(ColorLabel::Red);
        let red = Mark::Label(ColorLabel::Red);

        apply_to_each(&mut records, &[0], Mark::Tag);
        apply_to_each(&mut records, &[0], red);

        assert_eq!(
            (records[0].tagged, records[0].label),
            (true, Some(ColorLabel::Red))
        );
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
