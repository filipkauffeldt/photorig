use photorig_core::{Action, MetadataFields};
use photorig_meta::{FieldSelection, copy_metadata, paste_metadata};
use rune::Tx;

use super::State;
use crate::metadata::Written;

const PASTING_JOB_LABEL: &str = "Pasting metadata";

impl State {
    pub(super) fn apply_metadata_action(&mut self, action: Action, transaction: &mut Tx) -> bool {
        match action {
            Action::SaveAndNextImage | Action::SaveAndPreviousImage => {
                self.save_and_move(action, transaction)
            }
            Action::FocusCaption => self.focus_caption(),
            Action::FocusKeywords => self.focus_keywords(),
            Action::ExpandCodes => self.expand_focused_field(),
            Action::CopyMetadataDefault => self.copy_current_metadata(),
            Action::PasteMetadata => self.paste_copied_metadata(transaction),
            Action::PastePreviousMetadata => self.paste_previous_metadata(transaction),
            Action::ApplyTemplate => self.apply_active_template(transaction),
            _ => false,
        }
    }

    fn save_and_move(&mut self, action: Action, transaction: &mut Tx) -> bool {
        let field_to_return_to = self.focused_field();
        self.commit_open_field();
        let next = self.navigation_target(action);
        let Some(target) = next.filter(|&target| target != self.browsing.cursor()) else {
            return true;
        };
        self.move_cursor(target, transaction);
        if let Some(field) = field_to_return_to {
            self.focus_field(field);
        }
        true
    }

    fn copy_current_metadata(&mut self) -> bool {
        self.open_fields_of(self.browsing.cursor());
        let selection = self.settings.copy_fields.selection();
        let fields = self
            .current_photo()
            .and_then(|photo| self.metadata.fields(photo));
        self.metadata_tools.copy_fields_of(fields, selection)
    }

    fn paste_copied_metadata(&mut self, transaction: &mut Tx) -> bool {
        let Some(copied) = self.metadata_tools.copied_metadata().cloned() else {
            return false;
        };
        self.paste_onto_selection(copied.fields, copied.selection, transaction)
    }

    fn paste_previous_metadata(&mut self, transaction: &mut Tx) -> bool {
        self.commit_typing();
        let Some(previous) = self.photo_before_the_selection() else {
            return false;
        };
        let Some(photo) = self.open_fields_of(previous) else {
            return false;
        };
        let Some(source) = self.metadata.fields(photo) else {
            return false;
        };
        let selection = self.settings.copy_fields.selection();
        let copied = copy_metadata(source, &selection);
        self.paste_onto_selection(copied, selection, transaction)
    }

    fn photo_before_the_selection(&self) -> Option<usize> {
        let first_selected = self.browsing.action_targets().first().copied()?;
        let position = self.browsing.order().position_of(first_selected)?;
        self.browsing.order().get(position.checked_sub(1)?)
    }

    fn paste_onto_selection(
        &mut self,
        copied: MetadataFields,
        selection: FieldSelection,
        transaction: &mut Tx,
    ) -> bool {
        self.commit_typing();
        let targets = self.browsing.action_targets();
        self.apply_once_opened(
            targets,
            PASTING_JOB_LABEL,
            transaction,
            move |state, targets, _| {
                state.paste_onto_opened(&copied, &selection, &targets);
            },
        );
        true
    }

    fn paste_onto_opened(
        &mut self,
        copied: &MetadataFields,
        selection: &FieldSelection,
        targets: &[usize],
    ) {
        let writes = targets
            .iter()
            .filter_map(|&index| {
                let photo = self.photos.record(index)?.id;
                let current = self.metadata.fields(photo)?;
                let pasted = paste_metadata(copied, current, selection);
                Some((photo, pasted.fields))
            })
            .collect();
        let written = self.metadata.write(writes);
        self.refresh_inspector();
        if let Some(written) = written {
            self.notices
                .show_undo_toast(pasted_message(written), written.step);
        }
    }
}

fn pasted_message(written: Written) -> String {
    format!(
        "Pasted {} to {}",
        counted(written.field_count, "field"),
        counted(written.photo_count, "photo")
    )
}

pub(super) fn counted(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    }
}
