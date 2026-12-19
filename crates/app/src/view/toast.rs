use rune::{Align, El, Side, Tx};
use rune_kit::{Toast, ToastRegion};
use rune_theme_opencode::icons;

use super::DIALOG_CORNER;
use super::batch_jobs::beside_the_popover as beside_the_batch_jobs_popover;
use super::copy_fields::COPY_FIELDS_CORNER;
use super::folded_filters::FILTER_POPOVER_CORNER;
use super::problem::details_button;
use super::update_notice::update_notice;
use crate::state::{Overlay, ProblemSource, State};
use crate::theme::{kit, space};

pub(super) fn toast(state: &State) -> Option<El> {
    let notices: Vec<El> = update_notice(state)
        .into_iter()
        .chain(state.notices.toast().map(passing_toast))
        .collect();
    if notices.is_empty() {
        return None;
    }
    let region = (notices.into_iter())
        .fold(ToastRegion::new(), ToastRegion::toast)
        .build(kit());
    let placed = match &state.overlay {
        Overlay::None | Overlay::FindReplace(_) => region,
        Overlay::CopyFields => pressable_beside_the_popover(region, COPY_FIELDS_CORNER),
        Overlay::Filters => pressable_beside_the_popover(region, FILTER_POPOVER_CORNER),
        Overlay::BatchJobs => beside_the_batch_jobs_popover(region),
        _ => pressable_beside_the_dialog(region),
    };
    Some(placed)
}

fn passing_toast(shown: &crate::state::Toast) -> El {
    let mut toast = Toast::new("toast", shown.message.clone());
    if shown.detail.is_some() {
        toast = toast.lead(details_button(ProblemSource::Toast));
    }
    if shown.undo.is_some() {
        toast = toast
            .icon(kit(), &icons::CHECK)
            .action(kit(), "Undo", true, undo);
    }
    if shown.copies_diagnostics {
        toast = toast.action(kit(), "Copy diagnostics", true, copy_diagnostics);
    }
    toast.build(kit())
}

fn pressable_beside_the_dialog(region: El) -> El {
    region.anchored(DIALOG_CORNER, Side::Bottom, Align::End, space::M)
}

fn pressable_beside_the_popover(region: El, corner: &'static str) -> El {
    region.anchored(corner, Side::Left, Align::End, space::M)
}

fn undo(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.undo_from_toast(transaction);
}

fn copy_diagnostics(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.copy_diagnostics(transaction);
}
