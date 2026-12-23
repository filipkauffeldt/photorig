use rune::{El, Tx};
use rune_kit::Toast;

use super::file_ops::{Confirmation, confirmation_sheet};
use super::problem::details_button;
use crate::state::{DiscardQuestion, Overlay, ProblemSource, State};
use crate::theme::kit;

pub(super) fn unsaved_notice(state: &State) -> Option<El> {
    if matches!(
        state.overlay.top,
        Overlay::QuitConfirmation | Overlay::ConfirmDiscard(_)
    ) {
        return None;
    }
    let message = state.unsaved_metadata_notice()?;
    Some(
        Toast::new("unsaved-notice", message)
            .lead(details_button(ProblemSource::UnsavedMetadata))
            .action(kit(), "Discard", false, ask_to_discard)
            .action(kit(), "Retry", true, retry)
            .build(kit()),
    )
}

fn retry(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.retry_unsaved_metadata();
}

fn ask_to_discard(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.ask_to_discard_unsaved_metadata();
}

pub(super) fn discard_dialog(question: &DiscardQuestion) -> El {
    confirmation_sheet(Confirmation {
        sheet_key: "discard-sheet",
        title: "Discard changes",
        close_key: "close-discard",
        subject: question.subject().to_owned(),
        cancel_key: "cancel-discard",
        confirm_label: "Discard",
        confirm_key: "confirm-discard",
        confirm: |state, _| state.discard_unsaved_metadata(),
        cancel_is_default: true,
    })
}
