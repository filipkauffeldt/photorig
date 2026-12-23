mod import;
mod records;
mod startup;
mod writer;

pub(crate) use import::{OldData, OldSettingsState, state_keys_in};
pub(crate) use records::{Change, SaveError, SavedState, UserSave};
pub(crate) use startup::StateAtStart;
pub(crate) use writer::{Report, StateWriter};

#[cfg(test)]
pub(crate) fn saved_in(database: &std::path::Path) -> SavedState {
    load_for_a_test(database).1
}

#[cfg(test)]
pub(crate) fn writer_into(database: &std::path::Path) -> StateWriter {
    StateWriter::start(load_for_a_test(database).0).unwrap()
}

#[cfg(test)]
fn load_for_a_test(database: &std::path::Path) -> (records::Records, SavedState) {
    let opened = photorig_state::open_or_start_over(database).unwrap();
    records::Records::load(opened.database).unwrap()
}
