use rune::El;

use crate::state::State;
use crate::view::ingest::{TypesAndLock, ingest_fields};

pub(super) fn ingest_settings(state: &State) -> El {
    ingest_fields(state, TypesAndLock::OwnRows)
}
