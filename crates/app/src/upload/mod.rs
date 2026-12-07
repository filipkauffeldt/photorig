pub(crate) mod connection_test;
pub(crate) mod marks_file;
pub(crate) mod queue_file;
pub(crate) mod work;

use crate::state::State;

pub(crate) fn open_upload_dialog(state: &mut State) -> bool {
    state.open_upload_dialog()
}

pub(crate) fn open_export_dialog(state: &mut State) -> bool {
    state.open_export_dialog()
}

pub(crate) fn finished_over_total(state: &State) -> Option<String> {
    let total = state.uploads.jobs().len();
    let finished = total - state.uploads.unfinished_count();
    (finished < total).then(|| format!("{finished} / {total}"))
}

pub(crate) fn sending_fraction(state: &State) -> Option<f32> {
    state.uploads.sending_fraction()
}
