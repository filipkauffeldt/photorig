use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::IngestError;
use crate::copy::CopyContext;
use crate::ledger::FileKey;

const MAX_NAME_ATTEMPTS: u32 = 10_000;
const MAX_NAME_TAKEN_RETRIES: u32 = 100;
const LONGEST_PAUSE_BEFORE_RETRY_MILLIS: u64 = 10;

// Shared by the sessions of the process: two of them may claim in one destination at once.
static RESERVED_STEMS: LazyLock<Mutex<HashMap<String, Reservation>>> =
    LazyLock::new(Mutex::default);
static NEXT_SESSION_NUMBER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
struct Reservation {
    session_number: u64,
    holders: Vec<FileKey>,
}

// One session's reservations, which last as long as it does.
#[derive(Debug)]
pub(crate) struct ReservedStems {
    session_number: u64,
}

impl Default for ReservedStems {
    fn default() -> Self {
        Self {
            session_number: NEXT_SESSION_NUMBER.fetch_add(1, Ordering::Relaxed),
        }
    }
}

impl ReservedStems {
    pub(crate) fn is_reserved_by_others(&self, stem_key: &str, own_files: &[FileKey]) -> bool {
        is_held_by_others(&reserved_stems(), stem_key, own_files)
    }

    pub(crate) fn try_reserve(&self, stem_key: &str, own_files: &[FileKey]) -> bool {
        let mut stems = reserved_stems();
        let is_reserved_by_others = is_held_by_others(&stems, stem_key, own_files);
        if !is_reserved_by_others {
            let reservation = Reservation {
                session_number: self.session_number,
                holders: own_files.to_vec(),
            };
            stems.insert(stem_key.to_owned(), reservation);
        }
        !is_reserved_by_others
    }

    pub(crate) fn join(&self, stem_key: &str, own_files: &[FileKey]) {
        let mut stems = reserved_stems();
        let reservation = stems.entry(stem_key.to_owned()).or_insert(Reservation {
            session_number: self.session_number,
            holders: Vec::new(),
        });
        reservation.holders.extend_from_slice(own_files);
    }

    pub(crate) fn release(&self, stem_key: &str) {
        reserved_stems().remove(stem_key);
    }
}

impl Drop for ReservedStems {
    fn drop(&mut self) {
        reserved_stems().retain(|_, reservation| reservation.session_number != self.session_number);
    }
}

fn is_held_by_others(
    stems: &HashMap<String, Reservation>,
    stem_key: &str,
    own_files: &[FileKey],
) -> bool {
    stems.get(stem_key).is_some_and(|reservation| {
        !reservation
            .holders
            .iter()
            .any(|holder| own_files.contains(holder))
    })
}

fn reserved_stems() -> MutexGuard<'static, HashMap<String, Reservation>> {
    RESERVED_STEMS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StemState {
    Vacant,
    HoldsSameContent,
    Occupied,
}

pub(crate) struct Claim<T> {
    pub(crate) stem: String,
    pub(crate) key: String,
    pub(crate) prepared: T,
}

pub(crate) fn stem_key(primary_root: &Path, folder: &Path, stem: &str) -> String {
    // Lowercased because exFAT, NTFS and APFS treat names differing only in case as one.
    primary_root
        .join(folder)
        .join(stem)
        .to_string_lossy()
        .to_lowercase()
}

pub(crate) fn retry_while_name_is_taken<T>(
    mut claim_and_publish: impl FnMut() -> Result<T, IngestError>,
) -> Result<T, IngestError> {
    let mut retries = 0;
    loop {
        match claim_and_publish() {
            Err(IngestError::NameTakenMeanwhile(_)) if retries < MAX_NAME_TAKEN_RETRIES => {
                retries += 1;
                pause_before_retry(retries);
            }
            outcome => return outcome,
        }
    }
}

fn pause_before_retry(retries: u32) {
    let pause_millis = u64::from(retries).min(LONGEST_PAUSE_BEFORE_RETRY_MILLIS);
    thread::sleep(Duration::from_millis(pause_millis));
}

pub(crate) fn claim_free_stem<T>(
    context: &CopyContext,
    own_files: &[FileKey],
    wanted_stem: &str,
    key_for: impl Fn(&str) -> String,
    mut inspect: impl FnMut(&str) -> Result<(StemState, T), IngestError>,
) -> Result<Claim<T>, IngestError> {
    for stem in candidate_stems(wanted_stem) {
        let key = key_for(&stem);
        if !context.reserved_stems.try_reserve(&key, own_files) {
            continue;
        }
        let usable = inspect(&stem).and_then(|(state, prepared)| {
            let is_usable = is_usable(context, state, &key, own_files)?;
            Ok(is_usable.then_some(prepared))
        });
        match usable {
            Ok(Some(prepared)) => {
                return Ok(Claim {
                    stem,
                    key,
                    prepared,
                });
            }
            Ok(None) => context.reserved_stems.release(&key),
            Err(failure) => {
                context.reserved_stems.release(&key);
                return Err(failure);
            }
        }
    }
    Err(IngestError::NoFreeName(wanted_stem.to_owned()))
}

fn is_usable(
    context: &CopyContext,
    state: StemState,
    stem_key: &str,
    own_files: &[FileKey],
) -> Result<bool, IngestError> {
    match state {
        StemState::Vacant => Ok(true),
        StemState::HoldsSameContent => {
            if !context.settings.filters.skip_ingested {
                return Ok(false);
            }
            is_left_over_from_an_interrupted_run(context, stem_key, own_files)
        }
        StemState::Occupied => Ok(false),
    }
}

fn is_left_over_from_an_interrupted_run(
    context: &CopyContext,
    stem_key: &str,
    own_files: &[FileKey],
) -> Result<bool, IngestError> {
    let is_owned_by_another_file = context
        .ledger
        .is_stem_owned_by_other_files(stem_key, own_files)?;
    Ok(!is_owned_by_another_file)
}

pub(crate) fn candidate_stems(wanted_stem: &str) -> impl Iterator<Item = String> + '_ {
    (0..MAX_NAME_ATTEMPTS).map(|attempt| stem_for_attempt(wanted_stem, attempt))
}

fn stem_for_attempt(wanted_stem: &str, attempt: u32) -> String {
    match attempt {
        0 => wanted_stem.to_owned(),
        suffix => format!("{wanted_stem}_{suffix}"),
    }
}
