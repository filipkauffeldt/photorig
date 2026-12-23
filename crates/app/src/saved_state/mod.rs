mod import;
mod records;
mod startup;
mod writer;

pub(crate) use import::{OldData, OldSettingsState, state_keys_in};
pub(crate) use records::{Change, SavedState};
pub(crate) use startup::StateAtStart;
pub(crate) use writer::StateWriter;

#[cfg(test)]
pub(crate) fn saved_in(database: &std::path::Path) -> SavedState {
    let opened = photorig_state::open_or_start_over(database).unwrap();
    records::Records::load(opened.database).unwrap().1
}
