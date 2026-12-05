use rune::{Align, El, Side, Tx};
use rune_kit::{Toast, ToastRegion};
use rune_theme_opencode::icons;

use super::DIALOG_CORNER;
use super::copy_fields::COPY_FIELDS_CORNER;
use super::problem::details_button;
use crate::state::{Overlay, ProblemSource, State};
use crate::theme::{kit, space};

pub(super) fn toast(state: &State) -> Option<El> {
    let shown = state.toast.as_ref()?;
    let mut toast = Toast::new("toast", shown.message.clone());
    if shown.detail.is_some() {
        toast = toast.lead(details_button(ProblemSource::Toast));
    }
    if shown.undo.is_some() {
        toast = toast
            .icon(kit(), &icons::CHECK)
            .action(kit(), "Undo", true, undo);
    }
    let region = ToastRegion::new().toast(toast.build(kit())).build(kit());
    let placed = match state.overlay {
        Overlay::None => region,
        Overlay::CopyFields => pressable_beside_the_copy_fields_popover(region),
        _ => pressable_beside_the_dialog(region),
    };
    Some(placed)
}

fn pressable_beside_the_dialog(region: El) -> El {
    region.anchored(DIALOG_CORNER, Side::Bottom, Align::End, space::M)
}

fn pressable_beside_the_copy_fields_popover(region: El) -> El {
    region.anchored(COPY_FIELDS_CORNER, Side::Left, Align::End, space::M)
}

fn undo(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.undo_from_toast(transaction);
}
