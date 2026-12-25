use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::time::SystemTime;

use photorig_core::file_replacement;

use crate::error::{MetaError, Result};
use crate::tiff_rewrite::stamp_of;

pub(crate) fn replace_file_with_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    Ok(file_replacement::replace_file(path, bytes)?)
}

// why: until its folder is on disk too, a power cut can still take a new file's name; Windows
// writes that with the file, and a share that cannot do it is no reason to fail a save
pub(crate) fn sync_the_folder_of(path: &Path) {
    #[cfg(unix)]
    {
        let folder = path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty());
        let _ = File::open(folder.unwrap_or(Path::new("."))).and_then(|folder| folder.sync_all());
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub(crate) fn replace_file_with(
    path: &Path,
    write_contents: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    file_replacement::replace_file_with(path, write_contents)
}

/// Replaces the file that was read as `stamp_when_read` by the one `write` makes of it, once that
/// is on disk and `check` accepts it. The old file stays until then.
pub(crate) fn replace_with_a_checked_copy(
    path: &Path,
    new_length: u64,
    stamp_when_read: (u64, Option<SystemTime>),
    write: impl FnOnce(&mut File) -> Result<()>,
    check: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    refuse_a_disk_too_full(free_bytes_beside(path), new_length)?;
    replace_file_with(path, |copy| {
        write(copy)?;
        copy.sync_all()?;
        // why: another program may have saved while we copied, and renaming over that would lose it
        if stamp_of(&fs::metadata(path)?) != stamp_when_read {
            return Err(MetaError::FileChanged);
        }
        check(copy)
    })
}

fn free_bytes_beside(path: &Path) -> Option<u64> {
    let target = fs::canonicalize(path).ok()?;
    fs4::available_space(target.parent()?).ok()
}

// A disk that cannot say is tried, and the write fails if it is full.
pub(crate) fn refuse_a_disk_too_full(free_bytes: Option<u64>, needed: u64) -> Result<()> {
    match free_bytes.is_some_and(|free| free < needed) {
        true => Err(io::Error::from(io::ErrorKind::StorageFull).into()),
        false => Ok(()),
    }
}
