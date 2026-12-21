use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_file_with(path, |part_file| part_file.write_all(bytes))
}

pub fn replace_file_with<E: From<io::Error>>(
    path: &Path,
    write_contents: impl FnOnce(&mut File) -> Result<(), E>,
) -> Result<(), E> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let part_path = part_path_for(&target);
    let outcome = write_part_file_then_rename(&target, &part_path, write_contents);
    if outcome.is_err() {
        let _ = fs::remove_file(&part_path);
    }
    outcome
}

fn write_part_file_then_rename<E: From<io::Error>>(
    target: &Path,
    part_path: &Path,
    write_contents: impl FnOnce(&mut File) -> Result<(), E>,
) -> Result<(), E> {
    let mut part_file = File::create(part_path)?;
    write_contents(&mut part_file)?;
    part_file.flush()?;
    copy_permissions_of_existing_file(&part_file, target)?;
    part_file.sync_all()?;
    drop(part_file);
    Ok(rename_over_target(part_path, target)?)
}

#[cfg(not(windows))]
fn rename_over_target(part_path: &Path, target: &Path) -> io::Result<()> {
    fs::rename(part_path, target)
}

// Windows refuses to rename over a read-only file; the part file already carries the flag
#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn rename_over_target(part_path: &Path, target: &Path) -> io::Result<()> {
    let original_permissions = fs::metadata(target)
        .ok()
        .map(|existing| existing.permissions());
    if let Some(permissions) = original_permissions
        .as_ref()
        .filter(|found| found.readonly())
    {
        let mut writable = permissions.clone();
        writable.set_readonly(false);
        fs::set_permissions(target, writable)?;
    }
    let renamed = fs::rename(part_path, target);
    if let (Err(_), Some(permissions)) = (&renamed, original_permissions) {
        let _ = fs::set_permissions(target, permissions);
    }
    renamed
}

fn copy_permissions_of_existing_file(part_file: &File, target: &Path) -> io::Result<()> {
    if let Ok(existing) = fs::metadata(target) {
        part_file.set_permissions(existing.permissions())?;
    }
    Ok(())
}

fn part_path_for(path: &Path) -> PathBuf {
    let mut part_name = path.file_name().unwrap_or_default().to_owned();
    part_name.push(".part");
    path.with_file_name(part_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum CallerError {
        Refused,
        Io(io::ErrorKind),
    }

    impl From<io::Error> for CallerError {
        fn from(failure: io::Error) -> Self {
            Self::Io(failure.kind())
        }
    }

    fn part_files_in(folder: &Path) -> Vec<PathBuf> {
        fs::read_dir(folder)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "part")
            })
            .collect()
    }

    #[test]
    fn replaces_the_contents_and_leaves_no_part_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.jpg");
        fs::write(&path, b"old").unwrap();

        replace_file(&path, b"new contents").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"new contents");
        assert!(part_files_in(folder.path()).is_empty());
    }

    #[test]
    fn creates_the_file_when_there_is_nothing_to_replace() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("fresh.xmp");

        replace_file(&path, b"hello").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"hello");
    }

    #[test]
    fn a_failed_write_returns_the_callers_own_error_and_leaves_the_original_untouched() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.jpg");
        fs::write(&path, b"original bytes").unwrap();

        let failure = replace_file_with(&path, |part_file| {
            part_file.write_all(b"half of the new fi")?;
            Err(CallerError::Refused)
        });

        assert_eq!(failure, Err(CallerError::Refused));
        assert_eq!(fs::read(&path).unwrap(), b"original bytes");
        assert!(part_files_in(folder.path()).is_empty());
    }

    #[test]
    fn a_failed_rename_leaves_no_part_file() {
        let folder = tempfile::tempdir().unwrap();
        let occupied_by_a_folder = folder.path().join("taken.xmp");
        fs::create_dir(&occupied_by_a_folder).unwrap();

        let failure = replace_file(&occupied_by_a_folder, b"contents");

        assert!(failure.is_err());
        assert!(occupied_by_a_folder.is_dir());
        assert!(part_files_in(folder.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_replacement_keeps_the_unix_mode_of_the_original() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        for mode in [0o640, 0o444, 0o755] {
            let path = folder.path().join(format!("mode-{mode:o}.jpg"));
            fs::write(&path, b"old").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();

            replace_file(&path, b"new").unwrap();

            let kept = fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
            assert_eq!(kept, mode);
            assert_eq!(fs::read(&path).unwrap(), b"new");
        }
    }

    #[test]
    fn the_replacement_keeps_the_read_only_flag_of_the_original() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("locked.jpg");
        fs::write(&path, b"old").unwrap();
        let mut read_only = fs::metadata(&path).unwrap().permissions();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();

        replace_file(&path, b"new").unwrap();

        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }

    #[cfg(unix)]
    #[test]
    fn writing_through_a_symlink_replaces_the_file_it_points_at() {
        let folder = tempfile::tempdir().unwrap();
        let real = folder.path().join("real.xmp");
        let link = folder.path().join("link.xmp");
        fs::write(&real, b"old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        replace_file(&link, b"new").unwrap();

        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"new");
    }
}
