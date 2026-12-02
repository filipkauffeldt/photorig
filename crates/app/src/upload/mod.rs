pub(crate) mod connection_test;
pub(crate) mod work;

use crate::state::State;

pub(crate) fn open_upload_dialog(state: &mut State) -> bool {
    state.open_upload_dialog()
}

pub(crate) fn open_export_dialog(state: &mut State) -> bool {
    state.open_export_dialog()
}

pub(crate) fn queued_upload_count(state: &State) -> Option<usize> {
    let unfinished = state.uploads.unfinished_count();
    (unfinished > 0).then_some(unfinished)
}

pub(crate) fn sending_fraction(state: &State) -> Option<f32> {
    state.uploads.sending_fraction()
}
