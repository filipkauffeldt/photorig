use std::io;
use std::path::Path;
use std::thread;
use std::time::Duration;

use crate::IngestError;

pub(crate) const STATUS_DELETE_PENDING: u32 = 0xC000_0056;
const LONGEST_WAIT_FOR_A_DELETE_PENDING_NAME: Duration = Duration::from_secs(30);
const LONGEST_WAIT_FOR_A_DENIED_NAME: Duration = Duration::from_millis(100);
const SHORTEST_PAUSE: Duration = Duration::from_millis(1);
const LONGEST_PAUSE: Duration = Duration::from_millis(100);
const PAUSE_FRACTION_OF_WAIT_SO_FAR: u32 = 4;

#[derive(Debug)]
pub(crate) struct ProbeFailure {
    pub(crate) source: io::Error,
    pub(crate) nt_status: Option<u32>,
}

impl ProbeFailure {
    pub(crate) fn without_status(source: io::Error) -> Self {
        Self {
            source,
            nt_status: None,
        }
    }

    pub(crate) fn is_not_found(&self) -> bool {
        self.source.kind() == io::ErrorKind::NotFound
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureClass {
    DeletePending,
    AccessDenied,
    Real,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextStep {
    PauseThenInspectAgain(Duration),
    GiveUpOnDeletePending,
    ReportFailure,
}

pub(crate) fn classify_failure(failure: &ProbeFailure) -> FailureClass {
    match (failure.nt_status, failure.source.kind()) {
        (Some(STATUS_DELETE_PENDING), _) => FailureClass::DeletePending,
        (_, io::ErrorKind::PermissionDenied) => FailureClass::AccessDenied,
        _ => FailureClass::Real,
    }
}

pub(crate) fn next_step_after_failure(class: FailureClass, waited_so_far: Duration) -> NextStep {
    match class {
        FailureClass::Real => NextStep::ReportFailure,
        // Windows can deny a name being deleted without saying delete-pending: bugs.python.org/issue46785
        FailureClass::AccessDenied if waited_so_far >= LONGEST_WAIT_FOR_A_DENIED_NAME => {
            NextStep::ReportFailure
        }
        FailureClass::AccessDenied => {
            NextStep::PauseThenInspectAgain(pause_after_waiting(waited_so_far))
        }
        FailureClass::DeletePending if waited_so_far >= LONGEST_WAIT_FOR_A_DELETE_PENDING_NAME => {
            NextStep::GiveUpOnDeletePending
        }
        FailureClass::DeletePending => {
            NextStep::PauseThenInspectAgain(pause_after_waiting(waited_so_far))
        }
    }
}

fn pause_after_waiting(waited_so_far: Duration) -> Duration {
    (waited_so_far / PAUSE_FRACTION_OF_WAIT_SO_FAR).clamp(SHORTEST_PAUSE, LONGEST_PAUSE)
}

pub(crate) fn inspect_name<T>(
    path: &Path,
    inspect_once: impl FnMut() -> Result<T, ProbeFailure>,
) -> Result<T, IngestError> {
    inspect_name_pausing_with(path, inspect_once, thread::sleep)
}

fn inspect_name_pausing_with<T>(
    path: &Path,
    mut inspect_once: impl FnMut() -> Result<T, ProbeFailure>,
    mut pause: impl FnMut(Duration),
) -> Result<T, IngestError> {
    let mut waited_so_far = Duration::ZERO;
    loop {
        let failure = match inspect_once() {
            Ok(inspected) => return Ok(inspected),
            Err(failure) => failure,
        };
        match next_step_after_failure(classify_failure(&failure), waited_so_far) {
            NextStep::PauseThenInspectAgain(duration) => {
                waited_so_far += duration;
                pause(duration);
            }
            NextStep::GiveUpOnDeletePending => {
                return Err(IngestError::StillBeingDeleted(path.to_owned()));
            }
            NextStep::ReportFailure => {
                return Err(IngestError::WriteDestination {
                    path: path.to_owned(),
                    source: failure.source,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use crate::claim::StemState;

    use super::*;

    const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;

    fn delete_pending() -> ProbeFailure {
        ProbeFailure {
            source: io::Error::from(io::ErrorKind::PermissionDenied),
            nt_status: Some(STATUS_DELETE_PENDING),
        }
    }

    fn access_denied() -> ProbeFailure {
        ProbeFailure {
            source: io::Error::from(io::ErrorKind::PermissionDenied),
            nt_status: Some(STATUS_ACCESS_DENIED),
        }
    }

    #[test]
    fn only_the_delete_pending_status_marks_a_name_as_being_deleted() {
        let unstated_denial = ProbeFailure::without_status(io::ErrorKind::PermissionDenied.into());
        let other_failure = ProbeFailure::without_status(io::ErrorKind::InvalidInput.into());

        assert_eq!(
            classify_failure(&delete_pending()),
            FailureClass::DeletePending
        );
        assert_eq!(
            classify_failure(&access_denied()),
            FailureClass::AccessDenied
        );
        assert_eq!(
            classify_failure(&unstated_denial),
            FailureClass::AccessDenied
        );
        assert_eq!(classify_failure(&other_failure), FailureClass::Real);
    }

    #[test]
    fn a_delete_pending_name_is_waited_for_with_pauses_that_grow_to_a_cap() {
        let pause_after = |seconds| {
            next_step_after_failure(FailureClass::DeletePending, Duration::from_secs(seconds))
        };

        assert_eq!(
            next_step_after_failure(FailureClass::DeletePending, Duration::ZERO),
            NextStep::PauseThenInspectAgain(SHORTEST_PAUSE)
        );
        assert_eq!(
            pause_after(1),
            NextStep::PauseThenInspectAgain(LONGEST_PAUSE)
        );
        assert_eq!(
            pause_after(29),
            NextStep::PauseThenInspectAgain(LONGEST_PAUSE)
        );
    }

    #[test]
    fn a_name_still_delete_pending_after_the_longest_wait_is_given_up_on() {
        assert_eq!(
            next_step_after_failure(
                FailureClass::DeletePending,
                LONGEST_WAIT_FOR_A_DELETE_PENDING_NAME
            ),
            NextStep::GiveUpOnDeletePending
        );
    }

    #[test]
    fn a_real_failure_is_reported_at_once_however_little_has_been_waited() {
        for waited in [Duration::ZERO, Duration::from_secs(60)] {
            assert_eq!(
                next_step_after_failure(FailureClass::Real, waited),
                NextStep::ReportFailure
            );
        }
    }

    #[test]
    fn a_delete_pending_name_that_clears_after_a_long_time_is_a_free_name() {
        let waited = Cell::new(Duration::ZERO);
        let time_until_gone = Duration::from_secs(5);

        let inspected = inspect_name_pausing_with(
            Path::new("day/shot.NEF"),
            || match waited.get() < time_until_gone {
                true => Err(delete_pending()),
                false => Ok(StemState::Vacant),
            },
            |duration| waited.set(waited.get() + duration),
        );

        assert_eq!(inspected.unwrap(), StemState::Vacant);
        assert!(waited.get() >= time_until_gone);
    }

    #[test]
    fn a_name_that_stays_delete_pending_is_reported_as_still_being_deleted() {
        let waited = Cell::new(Duration::ZERO);

        let inspected = inspect_name_pausing_with(
            Path::new("day/shot.NEF"),
            || Err::<StemState, _>(delete_pending()),
            |duration| waited.set(waited.get() + duration),
        );

        let failure = inspected.unwrap_err();
        assert!(
            matches!(&failure, IngestError::StillBeingDeleted(path) if path == Path::new("day/shot.NEF"))
        );
        assert_eq!(
            failure.to_string(),
            "day/shot.NEF is still being deleted by another program"
        );
        assert!(waited.get() >= LONGEST_WAIT_FOR_A_DELETE_PENDING_NAME);
    }

    #[test]
    fn a_denial_that_clears_is_a_free_name() {
        let attempts = Cell::new(0);

        let inspected = inspect_name_pausing_with(
            Path::new("day/shot.NEF"),
            || {
                attempts.set(attempts.get() + 1);
                match attempts.get() {
                    1 => Err(access_denied()),
                    _ => Ok(StemState::Vacant),
                }
            },
            |_| {},
        );

        assert_eq!(inspected.unwrap(), StemState::Vacant);
    }

    #[test]
    fn a_denial_that_stays_is_reported_with_its_own_error_after_a_short_wait() {
        let waited = Cell::new(Duration::ZERO);

        let inspected = inspect_name_pausing_with(
            Path::new("day/shot.NEF"),
            || Err::<StemState, _>(access_denied()),
            |duration| waited.set(waited.get() + duration),
        );

        let Err(IngestError::WriteDestination { path, source }) = inspected else {
            panic!("expected the real access error, got {inspected:?}");
        };
        assert_eq!(path, Path::new("day/shot.NEF"));
        assert_eq!(source.kind(), io::ErrorKind::PermissionDenied);
        assert!(waited.get() >= LONGEST_WAIT_FOR_A_DENIED_NAME);
        assert!(waited.get() < LONGEST_WAIT_FOR_A_DENIED_NAME * 2);
    }

    #[test]
    fn a_failure_that_is_no_denial_is_reported_at_once() {
        let pauses = Cell::new(0);

        let inspected = inspect_name_pausing_with(
            Path::new("day/shot.NEF"),
            || {
                Err::<StemState, _>(ProbeFailure::without_status(
                    io::ErrorKind::InvalidInput.into(),
                ))
            },
            |_| pauses.set(pauses.get() + 1),
        );

        assert!(inspected.is_err());
        assert_eq!(pauses.get(), 0);
    }

    #[test]
    fn the_real_error_names_the_path_and_never_claims_a_name_collision() {
        let inspected = inspect_name_pausing_with(
            Path::new("day/shot.NEF"),
            || Err::<StemState, _>(access_denied()),
            |_| {},
        );

        let message = inspected.unwrap_err().to_string();
        assert!(
            message.starts_with("cannot write day/shot.NEF: "),
            "{message}"
        );
        assert!(!message.contains("appeared while"), "{message}");
    }

    #[test]
    fn a_name_that_inspects_cleanly_is_never_waited_for() {
        let pauses = Cell::new(0);

        let inspected = inspect_name_pausing_with(
            Path::new("day/shot.NEF"),
            || Ok(StemState::Occupied),
            |_| pauses.set(pauses.get() + 1),
        );

        assert_eq!(inspected.unwrap(), StemState::Occupied);
        assert_eq!(pauses.get(), 0);
    }
}
