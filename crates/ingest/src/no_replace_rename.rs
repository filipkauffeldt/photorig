use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

pub fn rename_without_replacing(from: &Path, to: &Path) -> io::Result<()> {
    match rename_asking_the_system_not_to_replace(from, to) {
        Err(failure) if system_cannot_refuse_replacing(&failure) => {
            link_or_rename_after_checking_name_is_free(from, to)
        }
        outcome => outcome,
    }
}

fn system_cannot_refuse_replacing(failure: &io::Error) -> bool {
    matches!(
        failure.kind(),
        ErrorKind::Unsupported | ErrorKind::InvalidInput
    )
}

fn link_or_rename_after_checking_name_is_free(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Ok(()) => fs::remove_file(from),
        Err(failure) if failure.kind() == ErrorKind::AlreadyExists => Err(failure),
        Err(_) => rename_after_checking_name_is_free(from, to),
    }
}

fn rename_after_checking_name_is_free(from: &Path, to: &Path) -> io::Result<()> {
    match to.try_exists()? {
        true => Err(io::Error::new(
            ErrorKind::AlreadyExists,
            format!("{} already exists", to.display()),
        )),
        false => fs::rename(from, to),
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_asking_the_system_not_to_replace(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

#[cfg(windows)]
fn rename_asking_the_system_not_to_replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let null_terminated =
        |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain(Some(0)).collect() };
    let moved = unsafe {
        MoveFileExW(
            null_terminated(from).as_ptr(),
            null_terminated(to).as_ptr(),
            0,
        )
    };
    match moved {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn rename_asking_the_system_not_to_replace(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_files() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let from = folder.path().join("from.part");
        let to = folder.path().join("to.NEF");
        fs::write(&from, b"new").unwrap();
        (folder, from, to)
    }

    #[test]
    fn renames_onto_a_free_name() {
        let (_folder, from, to) = two_files();

        rename_without_replacing(&from, &to).unwrap();

        assert_eq!(fs::read(&to).unwrap(), b"new");
        assert!(!from.exists());
    }

    #[test]
    fn refuses_an_existing_target_and_leaves_both_files_intact() {
        let (_folder, from, to) = two_files();
        fs::write(&to, b"someone else's").unwrap();

        let failure = rename_without_replacing(&from, &to).unwrap_err();

        assert_eq!(failure.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&to).unwrap(), b"someone else's");
        assert_eq!(fs::read(&from).unwrap(), b"new");
    }

    #[test]
    fn the_check_then_rename_fallback_refuses_an_existing_target_too() {
        let (_folder, from, to) = two_files();
        fs::write(&to, b"someone else's").unwrap();

        let failure = link_or_rename_after_checking_name_is_free(&from, &to).unwrap_err();

        assert_eq!(failure.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&to).unwrap(), b"someone else's");
        assert_eq!(fs::read(&from).unwrap(), b"new");
    }

    #[test]
    fn the_check_then_rename_fallback_renames_onto_a_free_name() {
        let (_folder, from, to) = two_files();

        link_or_rename_after_checking_name_is_free(&from, &to).unwrap();

        assert_eq!(fs::read(&to).unwrap(), b"new");
        assert!(!from.exists());
    }
}
