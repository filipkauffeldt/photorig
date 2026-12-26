use std::fs::File;
use std::path::Path;

use photorig_core::file_replacement;

use crate::error::Result;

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
