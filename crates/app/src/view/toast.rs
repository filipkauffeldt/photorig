use rune::{El, Tx};
use rune_kit::{Toast, ToastRegion};
use rune_theme_opencode::icons;

use crate::state::State;
use crate::theme::kit;

pub(super) fn toast(state: &State) -> Option<El> {
    let shown = state.toast.as_ref()?;
    let mut toast = Toast::new("toast", shown.message.clone());
    if shown.undo.is_some() {
        toast = toast
            .icon(kit(), &icons::CHECK)
            .action(kit(), "Undo", true, undo);
    }
    Some(ToastRegion::new().toast(toast.build(kit())).build(kit()))
}

fn undo(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.undo_from_toast(transaction);
}
