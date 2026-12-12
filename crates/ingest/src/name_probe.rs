use std::fs::File;
use std::path::Path;

use crate::delete_pending::ProbeFailure;

#[cfg(not(windows))]
pub(crate) fn length_of(path: &Path) -> Result<u64, ProbeFailure> {
    std::fs::metadata(path)
        .map(|metadata| metadata.len())
        .map_err(ProbeFailure::without_status)
}

#[cfg(not(windows))]
pub(crate) fn open_for_reading(path: &Path) -> Result<File, ProbeFailure> {
    File::open(path).map_err(ProbeFailure::without_status)
}

#[cfg(windows)]
pub(crate) fn length_of(path: &Path) -> Result<u64, ProbeFailure> {
    windows::open_to_read_attributes(path)?
        .metadata()
        .map(|metadata| metadata.len())
        .map_err(ProbeFailure::without_status)
}

#[cfg(windows)]
pub(crate) fn open_for_reading(path: &Path) -> Result<File, ProbeFailure> {
    windows::open_to_read_data(path)
}

#[cfg(windows)]
pub(crate) mod windows {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, RawHandle};
    use std::path::Path;
    use std::ptr;

    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    use crate::delete_pending::ProbeFailure;
    use crate::verbatim_path::with_verbatim_prefix_when_long;

    use super::File;

    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn RtlGetLastNtStatus() -> i32;
    }

    pub(super) fn open_to_read_attributes(path: &Path) -> Result<File, ProbeFailure> {
        open(path, FILE_READ_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS)
    }

    pub(super) fn open_to_read_data(path: &Path) -> Result<File, ProbeFailure> {
        open(path, GENERIC_READ, 0)
    }

    fn open(path: &Path, access: u32, flags: u32) -> Result<File, ProbeFailure> {
        let wide_path = null_terminated_wide_path(path).map_err(ProbeFailure::without_status)?;
        let handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                flags,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(failure_of_the_call_that_just_failed());
        }
        Ok(unsafe { File::from_raw_handle(handle as RawHandle) })
    }

    fn failure_of_the_call_that_just_failed() -> ProbeFailure {
        // Read first and with nothing in between: the NT status is only the failed open's until another call overwrites it.
        let nt_status = unsafe { RtlGetLastNtStatus() } as u32;
        let source = io::Error::last_os_error();
        let status_belongs_to_the_denial =
            source.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32);
        ProbeFailure {
            source,
            nt_status: status_belongs_to_the_denial.then_some(nt_status),
        }
    }

    fn null_terminated_wide_path(path: &Path) -> io::Result<Vec<u16>> {
        let absolute = std::path::absolute(path)?;
        let wide: Vec<u16> = absolute.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut prefixed_when_long = with_verbatim_prefix_when_long(&wide);
        prefixed_when_long.push(0);
        Ok(prefixed_when_long)
    }

    #[cfg(test)]
    pub(crate) fn mark_for_deletion_while_held_open(path: &Path) -> File {
        use std::fs::OpenOptions;
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;

        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
        };

        let held = OpenOptions::new()
            .read(true)
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(path)
            .unwrap();
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        let marked = unsafe {
            SetFileInformationByHandle(
                held.as_raw_handle() as _,
                FileDispositionInfo,
                ptr::from_ref(&disposition).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        assert_ne!(marked, 0, "{}", io::Error::last_os_error());
        held
    }

    #[cfg(test)]
    mod tests {
        use std::fs;

        use crate::delete_pending::{FailureClass, STATUS_DELETE_PENDING, classify_failure};
        use crate::name_probe::length_of;

        use super::*;

        #[test]
        fn a_file_marked_for_deletion_while_held_open_is_classified_as_delete_pending() {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("shot.NEF");
            fs::write(&path, b"old").unwrap();
            let held = mark_for_deletion_while_held_open(&path);

            let failure = open_to_read_data(&path).unwrap_err();

            assert_eq!(failure.nt_status, Some(STATUS_DELETE_PENDING));
            assert_eq!(
                classify_failure(failure.nt_status),
                FailureClass::DeletePending
            );
            drop(held);
            assert!(open_to_read_data(&path).unwrap_err().is_not_found());
        }

        #[test]
        fn a_name_that_is_not_there_is_not_found_and_not_delete_pending() {
            let folder = tempfile::tempdir().unwrap();

            let failure = open_to_read_data(&folder.path().join("shot.NEF")).unwrap_err();

            assert!(failure.is_not_found());
            assert_eq!(classify_failure(failure.nt_status), FailureClass::Real);
        }

        #[test]
        fn a_file_in_a_very_long_path_is_found() {
            let folder = tempfile::tempdir().unwrap();
            let mut deep = folder.path().to_owned();
            while deep.as_os_str().len() < 300 {
                deep.push("a_folder_with_a_long_name_to_pass_the_legacy_limit");
            }
            let verbatim_deep = Path::new(r"\\?\").join(&deep);
            fs::create_dir_all(&verbatim_deep).unwrap();
            fs::write(verbatim_deep.join("shot.NEF"), b"old").unwrap();

            assert_eq!(length_of(&deep.join("shot.NEF")).unwrap(), 3);
        }
    }
}
