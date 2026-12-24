use rune::{Align, El, Side, Tx};
use rune_kit::{Toast, ToastRegion};
use rune_theme_opencode::icons;

use super::batch_jobs::beside_the_popover as beside_the_batch_jobs_popover;
use super::copy_fields::COPY_FIELDS_CORNER;
use super::folded_filters::FILTER_POPOVER_CORNER;
use super::metadata::ACTION_ROWS;
use super::problem::details_button;
use super::unsaved_notice::unsaved_notice;
use super::update_notice::update_notice;
use super::{DIALOG_CORNER, shows_the_metadata_panel};
use crate::state::{Overlay, ProblemSource, State};
use crate::theme::{kit, space};

pub(super) fn toast(state: &State) -> Option<El> {
    let unsaved = unsaved_notice(state);
    let stands_beside_the_action_rows =
        unsaved.is_some() && shows_the_metadata_panel(&state.browsing, &state.window.panels);
    let notices: Vec<El> = update_notice(state)
        .into_iter()
        .chain(unsaved)
        .chain(state.notices.toast().map(passing_toast))
        .collect();
    if notices.is_empty() {
        return None;
    }
    let region = (notices.into_iter())
        .fold(ToastRegion::new(), ToastRegion::toast)
        .build(kit());
    let placed = match &state.overlay.top {
        Overlay::None | Overlay::FindReplace(_) if stands_beside_the_action_rows => {
            pressable_left_of(region, ACTION_ROWS)
        }
        Overlay::None | Overlay::FindReplace(_) => region,
        Overlay::CopyFields => pressable_left_of(region, COPY_FIELDS_CORNER),
        Overlay::Filters => pressable_left_of(region, FILTER_POPOVER_CORNER),
        Overlay::BatchJobs => beside_the_batch_jobs_popover(region),
        _ => pressable_beside_the_dialog(region),
    };
    Some(placed)
}

fn passing_toast(shown: &crate::state::Toast) -> El {
    let mut toast = Toast::new("toast", shown.message.clone()).wrap_title(shown.wraps_message);
    if shown.detail.is_some() {
        toast = toast.lead(details_button(ProblemSource::Toast));
    }
    if shown.undo.is_some() {
        toast = toast
            .icon(kit(), &icons::CHECK)
            .action(kit(), "Undo", true, undo);
    }
    if shown.shows_hidden_crop {
        toast = toast.action(kit(), "Show", true, show_hidden_crop);
    }
    if shown.copies_diagnostics {
        toast = toast.action(kit(), "Copy diagnostics", true, copy_diagnostics);
    }
    toast.build(kit())
}

fn pressable_beside_the_dialog(region: El) -> El {
    region.anchored(DIALOG_CORNER, Side::Bottom, Align::End, space::M)
}

fn pressable_left_of(region: El, corner: &'static str) -> El {
    region.anchored(corner, Side::Left, Align::End, space::M)
}

fn undo(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.undo_from_toast(transaction);
}

fn show_hidden_crop(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.show_hidden_crop();
}

fn copy_diagnostics(state: &mut State, transaction: &mut Tx) {
    transaction.instant();
    state.copy_diagnostics(transaction);
}
