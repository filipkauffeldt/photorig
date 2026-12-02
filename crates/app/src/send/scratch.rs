use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::error::SendError;

const SCRATCH_FOLDER: &str = "culling-experiment-uploads";

static SCRATCH_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn scratch_directory() -> PathBuf {
    std::env::temp_dir().join(SCRATCH_FOLDER)
}

pub(crate) fn new_scratch_file(extension: &str) -> Result<PathBuf, SendError> {
    let directory = scratch_directory();
    std::fs::create_dir_all(&directory)
        .map_err(|failure| SendError::unwritable(&directory, failure))?;
    let sequence = SCRATCH_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    Ok(directory.join(format!("{}-{sequence}.{extension}", std::process::id())))
}

pub(crate) fn remove_leftovers_from_a_previous_run() {
    remove_leftovers_in(&scratch_directory());
}

fn remove_leftovers_in(directory: &Path) {
    std::fs::remove_dir_all(directory).ok();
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

        assert!(!scratch.exists());
    }

    #[test]
    fn a_new_scratch_file_has_a_name_nobody_else_got() {
        let first = new_scratch_file("jpg").unwrap();
        let second = new_scratch_file("jpg").unwrap();

        assert_ne!(first, second);
        assert_eq!(first.parent(), Some(scratch_directory().as_path()));
    }
}
