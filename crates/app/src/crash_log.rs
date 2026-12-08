use std::backtrace::Backtrace;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

use crate::{build_info, operating_system};

pub(crate) const KEPT_CRASH_LOGS: usize = 5;

const FILE_PREFIX: &str = "crash-";
const FILE_SUFFIX: &str = ".log";
const ANNOUNCED_FILE: &str = "announced";
const NAME_TIME_FORMAT: &str = "%Y%m%d-%H%M%S-%3f";
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S%.3f %:z";
const UNKNOWN: &str = "unknown";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CrashLog {
    pub(crate) name: String,
    pub(crate) text: String,
}

struct CrashReport {
    time: DateTime<Local>,
    thread: String,
    message: String,
    location: String,
    backtrace: String,
}

type PanicHook = Box<dyn Fn(&PanicHookInfo<'_>) + Send + Sync + 'static>;

pub(crate) fn install_panic_hook(folder: PathBuf, writes_in_headless_runs: bool) {
    operating_system::describe_in_the_background();
    let previous = std::panic::take_hook();
    std::panic::set_hook(hook_that_records_then_continues(
        folder,
        writes_in_headless_runs,
        previous,
    ));
}

fn hook_that_records_then_continues(
    folder: PathBuf,
    writes_in_headless_runs: bool,
    previous: PanicHook,
) -> PanicHook {
    Box::new(move |info| {
        if writes_in_headless_runs || rune::tooling::headless_run().is_none() {
            record_panic(&folder, info);
        }
        previous(info);
    })
}

fn record_panic(folder: &Path, info: &PanicHookInfo<'_>) {
    let report = CrashReport {
        time: Local::now(),
        thread: std::thread::current().name().unwrap_or(UNKNOWN).to_owned(),
        message: panic_message(info),
        location: panic_location(info),
        backtrace: Backtrace::force_capture().to_string(),
    };
    write_and_prune(folder, &report);
}

fn panic_message(info: &PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    match (
        payload.downcast_ref::<&str>(),
        payload.downcast_ref::<String>(),
    ) {
        (Some(message), _) => (*message).to_owned(),
        (None, Some(message)) => message.clone(),
        (None, None) => "a panic with no text".to_owned(),
    }
}

fn panic_location(info: &PanicHookInfo<'_>) -> String {
    match info.location() {
        Some(location) => format!(
            "{}:{}:{}",
            location.file(),
            location.line(),
            location.column()
        ),
        None => UNKNOWN.to_owned(),
    }
}

fn write_and_prune(folder: &Path, report: &CrashReport) {
    let name = file_name_at(report.time);
    let _ = std::fs::create_dir_all(folder);
    let _ = std::fs::write(folder.join(name), render(report));
    remove_all_but_the_newest(folder, KEPT_CRASH_LOGS);
}

fn file_name_at(time: DateTime<Local>) -> String {
    format!(
        "{FILE_PREFIX}{}{FILE_SUFFIX}",
        time.format(NAME_TIME_FORMAT)
    )
}

fn render(report: &CrashReport) -> String {
    format!(
        "PhotoRig crash log\n\
         Time: {}\n\
         Version: {}\n\
         Commit: {}\n\
         OS: {}\n\
         Thread: {}\n\
         Message: {}\n\
         Location: {}\n\
         \n\
         Backtrace:\n\
         {}\n",
        report.time.format(TIME_FORMAT),
        build_info::VERSION,
        build_info::COMMIT,
        operating_system::description_if_known(),
        report.thread,
        report.message,
        report.location,
        report.backtrace,
    )
}

fn crash_log_names_oldest_first(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with(FILE_PREFIX) && name.ends_with(FILE_SUFFIX))
        .collect();
    names.sort();
    names
}

fn remove_all_but_the_newest(folder: &Path, kept: usize) {
    let names = crash_log_names_oldest_first(folder);
    let surplus = names.len().saturating_sub(kept);
    for name in names.iter().take(surplus) {
        let _ = std::fs::remove_file(folder.join(name));
    }
}

pub(crate) fn newest_crash_log(folder: &Path) -> Option<CrashLog> {
    let name = crash_log_names_oldest_first(folder).pop()?;
    let text = std::fs::read_to_string(folder.join(&name)).ok()?;
    Some(CrashLog { name, text })
}

pub(crate) fn unannounced_crash_log(folder: &Path) -> Option<CrashLog> {
    let newest = newest_crash_log(folder)?;
    let announced = std::fs::read_to_string(folder.join(ANNOUNCED_FILE)).unwrap_or_default();
    (newest.name.as_str() > announced.trim()).then_some(newest)
}

pub(crate) fn mark_announced(folder: &Path, crash_log: &CrashLog) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    std::fs::write(folder.join(ANNOUNCED_FILE), &crash_log.name)
}

#[cfg(test)]
pub(crate) fn write_crash_log_for_tests(folder: &Path, message: &str, at: DateTime<Local>) {
    let report = CrashReport {
        time: at,
        thread: "main".into(),
        message: message.into(),
        location: "crates/app/src/somewhere.rs:10:5".into(),
        backtrace: "   0: photorig_app::somewhere\n   1: main".into(),
    };
    write_and_prune(folder, &report);
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use chrono::{Duration, TimeZone};

    use super::*;

    const PANICKING_THREAD: &str = "crash-test-thread";

    fn some_day() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 6, 15, 30, 12).unwrap()
    }

    #[test]
    fn a_panic_writes_a_log_with_the_message_location_thread_backtrace_and_build() {
        let folder = tempfile::tempdir().unwrap();
        let previous_ran = std::sync::Arc::new(AtomicBool::new(false));
        let flag = previous_ran.clone();
        let hook = hook_that_records_then_continues(
            folder.path().to_owned(),
            true,
            Box::new(move |_| flag.store(true, Ordering::SeqCst)),
        );
        let other_threads_keep_the_test_harness_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            match std::thread::current().name() == Some(PANICKING_THREAD) {
                true => hook(info),
                false => other_threads_keep_the_test_harness_hook(info),
            }
        }));

        let outcome = std::thread::Builder::new()
            .name(PANICKING_THREAD.into())
            .spawn(|| panic!("the album could not be opened"))
            .unwrap()
            .join();

        let log = newest_crash_log(folder.path()).expect("a crash log was written");
        assert!(outcome.is_err(), "the panic keeps going");
        assert!(
            previous_ran.load(Ordering::SeqCst),
            "the earlier hook still runs"
        );
        assert!(log.text.contains("Message: the album could not be opened"));
        assert!(log.text.contains(&format!("Thread: {PANICKING_THREAD}")));
        assert!(log.text.contains("Location: crates/app/src/crash_log.rs:"));
        assert!(log.text.contains("Backtrace:\n"));
        assert!(
            log.text
                .contains(&format!("Version: {}", build_info::VERSION))
        );
        assert!(
            log.text
                .contains(&format!("Commit: {}", build_info::COMMIT))
        );
        assert!(log.text.contains("OS: "));
        assert!(log.text.contains("Time: "));
    }

    #[test]
    fn only_the_five_newest_crash_logs_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        for minute in 0..8 {
            write_crash_log_for_tests(
                folder.path(),
                &format!("crash {minute}"),
                some_day() + Duration::minutes(minute),
            );
        }

        let names = crash_log_names_oldest_first(folder.path());

        assert_eq!(names.len(), KEPT_CRASH_LOGS);
        let newest = newest_crash_log(folder.path()).unwrap();
        assert!(newest.text.contains("Message: crash 7"));
        assert!(!names.contains(&file_name_at(some_day())));
    }

    #[test]
    fn a_crash_is_announced_once() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(unannounced_crash_log(folder.path()), None);
        write_crash_log_for_tests(folder.path(), "first", some_day());

        let crash = unannounced_crash_log(folder.path()).expect("a crash to announce");
        mark_announced(folder.path(), &crash).unwrap();
        assert_eq!(unannounced_crash_log(folder.path()), None);

        write_crash_log_for_tests(folder.path(), "second", some_day() + Duration::minutes(1));
        let later = unannounced_crash_log(folder.path()).expect("the later crash");
        assert!(later.text.contains("Message: second"));
    }

    #[test]
    fn a_folder_that_does_not_exist_has_no_crash() {
        let folder = tempfile::tempdir().unwrap();

        assert_eq!(newest_crash_log(&folder.path().join("nothing")), None);
    }
}
