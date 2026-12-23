use std::path::{Path, PathBuf};

use rusqlite::types::{FromSqlResult, Value, ValueRef};

// A path that is valid Unicode is stored as text; any other as the bytes the system knows it by.
pub(crate) fn column_of(path: &Path) -> Value {
    match path.to_str() {
        Some(text) => Value::Text(text.to_owned()),
        None => Value::Blob(bytes_of(path)),
    }
}

pub(crate) fn path_in(column: ValueRef<'_>) -> FromSqlResult<PathBuf> {
    match column {
        ValueRef::Blob(bytes) => Ok(path_of_bytes(bytes)),
        _ => column.as_str().map(PathBuf::from),
    }
}

#[cfg(unix)]
fn bytes_of(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;

    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn path_of_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;

    PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

#[cfg(windows)]
fn bytes_of(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;

    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
fn path_of_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;

    let (pairs, _) = bytes.as_chunks::<2>();
    let wide: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
    PathBuf::from(std::ffi::OsString::from_wide(&wide))
}
