use crate::state::State;

pub(crate) fn open_upload_dialog(_state: &mut State) -> bool {
    false
}

pub(crate) fn queued_upload_count(_state: &State) -> Option<usize> {
    None
}
