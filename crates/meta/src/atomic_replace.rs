use std::fs::File;
use std::path::Path;

use photorig_core::file_replacement;

use crate::error::Result;

pub(crate) fn replace_file_with_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    Ok(file_replacement::replace_file(path, bytes)?)
}

pub(crate) fn replace_file_with(
    path: &Path,
    write_contents: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    file_replacement::replace_file_with(path, write_contents)
}
