use crate::state::State;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CardProgress {
    pub(crate) name: String,
    pub(crate) speed: String,
    pub(crate) done: u32,
    pub(crate) total: u32,
    pub(crate) media: String,
    pub(crate) time_left: String,
}

pub(crate) fn open_ingest(_state: &mut State) -> bool {
    false
}

pub(crate) fn cards_in_progress(state: &State) -> &[CardProgress] {
    &state.ingest_cards
}
