use rune::{El, Tx};
use rune_kit::Toast;

use super::problem::details_button;
use crate::state::{Overlay, ProblemSource, State};
use crate::theme::kit;

pub(super) fn unsaved_notice(state: &State) -> Option<El> {
    if matches!(state.overlay, Overlay::QuitConfirmation) {
        return None;
    }
    let message = state.unsaved_metadata_notice()?;
    Some(
        Toast::new("unsaved-notice", message)
            .lead(details_button(ProblemSource::UnsavedMetadata))
            .action(kit(), "Retry", true, retry)
            .build(kit()),
    )
}

fn retry(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.retry_unsaved_metadata();
}
