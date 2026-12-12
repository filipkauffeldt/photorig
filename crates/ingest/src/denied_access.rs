use std::io;
use std::path::Path;
use std::thread;
use std::time::Duration;

use crate::IngestError;

const MAX_PAUSES_FOR_A_DELETE_PENDING_NAME: u32 = 25;
const PAUSE_FOR_A_DELETE_PENDING_NAME: Duration = Duration::from_millis(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Platform {
    Windows,
    Other,
}

impl Platform {
    pub(crate) fn current() -> Self {
        match cfg!(windows) {
            true => Self::Windows,
            false => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextStep {
    PauseThenInspectAgain(Duration),
    ReportFailure,
}

pub(crate) fn next_step_after_failure(
    platform: Platform,
    failure: io::ErrorKind,
    pauses_so_far: u32,
) -> NextStep {
    match (platform, failure) {
        (Platform::Windows, io::ErrorKind::PermissionDenied)
            if pauses_so_far < MAX_PAUSES_FOR_A_DELETE_PENDING_NAME =>
        {
            NextStep::PauseThenInspectAgain(PAUSE_FOR_A_DELETE_PENDING_NAME)
        }
        _ => NextStep::ReportFailure,
    }
}

pub(crate) fn inspect_name<T>(
    path: &Path,
    inspect_once: impl FnMut() -> io::Result<T>,
) -> Result<T, IngestError> {
    inspect_name_on(Platform::current(), path, inspect_once, thread::sleep)
}

fn inspect_name_on<T>(
    platform: Platform,
    path: &Path,
    mut inspect_once: impl FnMut() -> io::Result<T>,
    mut pause: impl FnMut(Duration),
) -> Result<T, IngestError> {
    let mut pauses_so_far = 0;
    loop {
        let source = match inspect_once() {
            Ok(inspected) => return Ok(inspected),
            Err(source) => source,
        };
        match next_step_after_failure(platform, source.kind(), pauses_so_far) {
            NextStep::PauseThenInspectAgain(duration) => {
                pauses_so_far += 1;
                pause(duration);
            }
            NextStep::ReportFailure => {
                return Err(IngestError::WriteDestination {
                    path: path.to_owned(),
                    source,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::PathBuf;

    use crate::claim::StemState;

    use super::*;

    fn access_denied() -> io::Error {
        io::Error::from(io::ErrorKind::PermissionDenied)
    }

    fn total_wait_when_access_stays_denied() -> Duration {
        (0..)
            .map_while(|pauses_so_far| {
                match next_step_after_failure(
                    Platform::Windows,
                    io::ErrorKind::PermissionDenied,
                    pauses_so_far,
                ) {
                    NextStep::PauseThenInspectAgain(duration) => Some(duration),
                    NextStep::ReportFailure => None,
                }
            })
            .sum()
    }

    #[test]
    fn windows_waits_for_a_denied_name_to_clear() {
        assert_eq!(
            next_step_after_failure(Platform::Windows, io::ErrorKind::PermissionDenied, 0),
            NextStep::PauseThenInspectAgain(PAUSE_FOR_A_DELETE_PENDING_NAME)
        );
    }

    #[test]
    fn windows_stops_waiting_once_the_pauses_are_used_up() {
        assert_eq!(
            next_step_after_failure(
                Platform::Windows,
                io::ErrorKind::PermissionDenied,
                MAX_PAUSES_FOR_A_DELETE_PENDING_NAME
            ),
            NextStep::ReportFailure
        );
    }

    #[test]
    fn the_wait_for_a_denied_name_is_short_but_not_instant() {
        let total_wait = total_wait_when_access_stays_denied();

        assert!(total_wait >= Duration::from_millis(100), "{total_wait:?}");
        assert!(total_wait <= Duration::from_millis(250), "{total_wait:?}");
    }

    #[test]
    fn other_platforms_report_denied_access_immediately() {
        assert_eq!(
            next_step_after_failure(Platform::Other, io::ErrorKind::PermissionDenied, 0),
            NextStep::ReportFailure
        );
    }

    #[test]
    fn failures_other_than_denied_access_are_never_waited_for() {
        for failure in [io::ErrorKind::TimedOut, io::ErrorKind::Other] {
            assert_eq!(
                next_step_after_failure(Platform::Windows, failure, 0),
                NextStep::ReportFailure,
                "{failure:?}"
            );
        }
    }

    #[test]
    fn denied_access_that_persists_is_reported_as_the_real_error_for_the_path() {
        let path = PathBuf::from("day/shot.NEF");
        let pauses = Cell::new(0);

        let inspected = inspect_name_on(
            Platform::Windows,
            &path,
            || Err::<StemState, _>(access_denied()),
            |_| pauses.set(pauses.get() + 1),
        );

        let Err(IngestError::WriteDestination {
            path: reported_path,
            source,
        }) = inspected
        else {
            panic!("expected the real access error, got {inspected:?}");
        };
        assert_eq!(reported_path, path);
        assert_eq!(source.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(pauses.get(), MAX_PAUSES_FOR_A_DELETE_PENDING_NAME);
    }

    #[test]
    fn the_reported_error_names_the_path_and_the_denial() {
        let inspected = inspect_name_on(
            Platform::Windows,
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
    fn denied_access_that_clears_because_the_name_is_gone_counts_as_a_free_name() {
        let inspections = Cell::new(0);
        let pauses = Cell::new(0);

        let inspected = inspect_name_on(
            Platform::Windows,
            Path::new("day/shot.NEF"),
            || {
                inspections.set(inspections.get() + 1);
                match inspections.get() {
                    1..=3 => Err(access_denied()),
                    _ => Ok(StemState::Vacant),
                }
            },
            |_| pauses.set(pauses.get() + 1),
        );

        assert_eq!(inspected.unwrap(), StemState::Vacant);
        assert_eq!(pauses.get(), 3);
    }

    #[test]
    fn denied_access_on_other_platforms_is_reported_without_any_wait() {
        let pauses = Cell::new(0);

        let inspected = inspect_name_on(
            Platform::Other,
            Path::new("day/shot.NEF"),
            || Err::<StemState, _>(access_denied()),
            |_| pauses.set(pauses.get() + 1),
        );

        assert!(matches!(
            inspected,
            Err(IngestError::WriteDestination { source, .. })
                if source.kind() == io::ErrorKind::PermissionDenied
        ));
        assert_eq!(pauses.get(), 0);
    }

    #[test]
    fn a_name_that_inspects_cleanly_is_never_waited_for() {
        let pauses = Cell::new(0);

        let inspected = inspect_name_on(
            Platform::Windows,
            Path::new("day/shot.NEF"),
            || Ok(StemState::Occupied),
            |_| pauses.set(pauses.get() + 1),
        );

        assert_eq!(inspected.unwrap(), StemState::Occupied);
        assert_eq!(pauses.get(), 0);
    }
}
