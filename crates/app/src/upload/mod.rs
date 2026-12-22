pub(crate) mod connection_test;
pub(crate) mod marks_file;
pub(crate) mod queue_file;
pub(crate) mod queue_writer;
pub(crate) mod retry_settings;
pub(crate) mod work;

use crate::state::{State, Uploads};

pub(crate) fn open_upload_dialog(state: &mut State) -> bool {
    state.open_upload_dialog()
}

pub(crate) fn open_export_dialog(state: &mut State) -> bool {
    state.open_export_dialog()
}

pub(crate) fn finished_over_total(uploads: &Uploads) -> Option<String> {
    let total = uploads.jobs().len();
    let finished = total - uploads.unfinished_count();
    (finished < total).then(|| format!("{finished} / {total}"))
}

pub(crate) fn sending_fraction(uploads: &Uploads) -> Option<f32> {
    uploads.sending_fraction()
}
