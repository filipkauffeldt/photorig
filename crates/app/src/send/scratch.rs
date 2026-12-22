use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use super::error::SendError;

const SCRATCH_FOLDER: &str = "photorig-uploads";
const IN_USE_LOCK: &str = "in-use.lock";

static SCRATCH_SEQUENCE: AtomicU64 = AtomicU64::new(0);
// Shared by every process with files in the folder, for as long as it runs. The system releases
// it however the process ends.
static SCRATCH_IN_USE: OnceLock<File> = OnceLock::new();

pub(crate) fn scratch_directory() -> PathBuf {
    std::env::temp_dir().join(SCRATCH_FOLDER)
}

pub(crate) fn new_scratch_file(extension: &str) -> Result<PathBuf, SendError> {
    let directory = scratch_directory();
    std::fs::create_dir_all(&directory)
        .map_err(|failure| SendError::unwritable(&directory, failure))?;
    if SCRATCH_IN_USE.get().is_none() {
        let lock = mark_as_in_use(&directory)
            .map_err(|failure| SendError::unwritable(&directory, failure))?;
        // Another thread may have been first; one shared lock is enough.
        let _ = SCRATCH_IN_USE.set(lock);
    }
    let sequence = SCRATCH_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    Ok(directory.join(format!("{}-{sequence}.{extension}", std::process::id())))
}

pub(crate) fn remove_leftovers_from_a_previous_run() {
    remove_leftovers_in(&scratch_directory());
}

fn mark_as_in_use(directory: &Path) -> std::io::Result<File> {
    let lock = open_lock_file(directory)?;
    lock.lock_shared()?;
    Ok(lock)
}

// Only while nobody holds the lock is every file in the folder left over.
fn remove_leftovers_in(directory: &Path) {
    let Ok(lock) = open_lock_file(directory) else {
        return;
    };
    if lock.try_lock().is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        // The lock file stays: removing it would let two processes lock different files.
        if entry.file_name() != IN_USE_LOCK {
            std::fs::remove_file(entry.path()).ok();
        }
    }
}

fn open_lock_file(directory: &Path) -> std::io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join(IN_USE_LOCK))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftover_temporary_files_are_removed_at_startup() {
        let parent = tempfile::tempdir().unwrap();
        let scratch = parent.path().join("scratch");
        std::fs::create_dir_all(&scratch).unwrap();
        std::fs::write(scratch.join("1-0.jpg"), b"left over").unwrap();

        remove_leftovers_in(&scratch);

        assert!(!scratch.join("1-0.jpg").exists());
    }

    #[test]
    fn a_second_start_leaves_the_files_a_running_instance_prepared() {
        let prepared = new_scratch_file("jpg").unwrap();
        std::fs::write(&prepared, b"about to be sent").unwrap();

        remove_leftovers_from_a_previous_run();

        assert!(prepared.is_file());
        std::fs::remove_file(prepared).unwrap();
    }

    #[test]
    fn a_new_scratch_file_has_a_name_nobody_else_got() {
        let first = new_scratch_file("jpg").unwrap();
        let second = new_scratch_file("jpg").unwrap();

        assert_ne!(first, second);
        assert_eq!(first.parent(), Some(scratch_directory().as_path()));
    }
}
