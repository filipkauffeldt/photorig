use photorig_core::{Action, ImageId, MetadataFields};
use photorig_meta::{FieldSelection, copy_metadata, paste_metadata};
use rune::Tx;

use super::State;
use crate::metadata::Written;

#[derive(Debug, Clone)]
pub(crate) struct CopiedMetadata {
    pub(crate) fields: MetadataFields,
    pub(crate) selection: FieldSelection,
}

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
            Action::PasteMetadata => self.paste_copied_metadata(),
            Action::PastePreviousMetadata => self.paste_previous_metadata(),
            Action::ApplyTemplate => self.apply_active_template(),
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
        let selection = self.settings.copy_fields.selection();
        self.metadata_tools.copied_metadata = self.current_fields().map(|fields| CopiedMetadata {
            fields: copy_metadata(fields, &selection),
            selection,
        });
        self.metadata_tools.copied_metadata.is_some()
    }

    fn paste_copied_metadata(&mut self) -> bool {
        let Some(copied) = self.metadata_tools.copied_metadata.clone() else {
            return false;
        };
        self.paste_onto_selection(&copied.fields, &copied.selection)
    }

    fn paste_previous_metadata(&mut self) -> bool {
        self.commit_typing();
        let Some(previous) = self.photo_before_the_selection() else {
            return false;
        };
        let Some(photo) = self.open_metadata(previous) else {
            return false;
        };
        let Some(source) = self.metadata.fields(photo) else {
            return false;
        };
        let selection = self.settings.copy_fields.selection();
        let copied = copy_metadata(source, &selection);
        self.paste_onto_selection(&copied, &selection)
    }

    fn photo_before_the_selection(&self) -> Option<usize> {
        let first_selected = self.browsing.action_targets().first().copied()?;
        let position = self.browsing.order().position_of(first_selected)?;
        self.browsing.order().get(position.checked_sub(1)?)
    }

    fn paste_onto_selection(
        &mut self,
        copied: &MetadataFields,
        selection: &FieldSelection,
    ) -> bool {
        self.commit_typing();
        let targets: Vec<ImageId> = self
            .browsing
            .action_targets()
            .into_iter()
            .filter_map(|index| self.open_metadata(index))
            .collect();
        let writes = targets
            .into_iter()
            .filter_map(|photo| {
                let current = self.metadata.fields(photo)?;
                let pasted = paste_metadata(copied, current, selection);
                Some((photo, pasted.fields))
            })
            .collect();
        let written = self.metadata.write(writes);
        self.refresh_inspector();
        let Some(written) = written else {
            return false;
        };
        self.show_undo_toast(pasted_message(written), written.step);
        true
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
