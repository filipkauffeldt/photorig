use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const PART_NAMES_TRIED: usize = 100;
// the longest file name ext4, APFS and NTFS accept
const LONGEST_FILE_NAME_BYTES: usize = 255;

pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_file_with(path, |part_file| part_file.write_all(bytes))
}

pub fn replace_file_with<E: From<io::Error>>(
    path: &Path,
    write_contents: impl FnOnce(&mut File) -> Result<(), E>,
) -> Result<(), E> {
    static NEXT_PART_NUMBER: AtomicU64 = AtomicU64::new(0);
    let part_numbers = std::iter::repeat_with(|| NEXT_PART_NUMBER.fetch_add(1, Ordering::Relaxed));
    replace_file_through_a_numbered_part(path, part_numbers, write_contents)
}

fn replace_file_through_a_numbered_part<E: From<io::Error>>(
    path: &Path,
    part_numbers: impl Iterator<Item = u64>,
    write_contents: impl FnOnce(&mut File) -> Result<(), E>,
) -> Result<(), E> {
    // renaming over a link would cut it, such as the one a dotfile manager made for a config file
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let (part_path, part_file) = create_part_file(&target, part_numbers)?;
    let outcome = write_sync_and_rename(part_file, &part_path, &target, write_contents);
    if outcome.is_err() {
        remove_part_file(&part_path);
    }
    outcome
}

fn create_part_file(
    target: &Path,
    part_numbers: impl Iterator<Item = u64>,
) -> io::Result<(PathBuf, File)> {
    for number in part_numbers.take(PART_NAMES_TRIED) {
        let part_path = part_path_for(target, number);
        match File::create_new(&part_path) {
            Err(_) if part_path.symlink_metadata().is_ok() => {}
            created => return created.map(|part_file| (part_path, part_file)),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn part_path_for(target: &Path, number: u64) -> PathBuf {
    let suffix = format!(".{}-{number}.part", std::process::id());
    let mut part_name = target.file_name().unwrap_or_default().to_owned();
    if part_name.len() + suffix.len() > LONGEST_FILE_NAME_BYTES {
        let mut cut = part_name.to_string_lossy().into_owned();
        while cut.len() + suffix.len() > LONGEST_FILE_NAME_BYTES {
            cut.pop();
        }
        part_name = cut.into();
    }
    part_name.push(suffix);
    target.with_file_name(part_name)
}

fn write_sync_and_rename<E: From<io::Error>>(
    mut part_file: File,
    part_path: &Path,
    target: &Path,
    write_contents: impl FnOnce(&mut File) -> Result<(), E>,
) -> Result<(), E> {
    copy_permissions_of_existing_file(&part_file, target)?;
    write_contents(&mut part_file)?;
    part_file.flush()?;
    part_file.sync_all()?;
    drop(part_file);
    Ok(rename_over_target(part_path, target)?)
}

fn copy_permissions_of_existing_file(part_file: &File, target: &Path) -> io::Result<()> {
    if let Ok(existing) = fs::metadata(target) {
        part_file.set_permissions(existing.permissions())?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn rename_over_target(part_path: &Path, target: &Path) -> io::Result<()> {
    fs::rename(part_path, target)
}

// Windows refuses to rename over a read-only file; the part file already carries the flag
#[cfg(windows)]
fn rename_over_target(part_path: &Path, target: &Path) -> io::Result<()> {
    let lifted_from_target = lift_read_only_flag(target)?;
    let renamed = fs::rename(part_path, target);
    if let (Err(_), Some(read_only)) = (&renamed, lifted_from_target) {
        let _ = fs::set_permissions(target, read_only);
    }
    renamed
}

fn remove_part_file(part_path: &Path) {
    // Windows refuses to delete a read-only file
    #[cfg(windows)]
    let _ = lift_read_only_flag(part_path);
    let _ = fs::remove_file(part_path);
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn lift_read_only_flag(path: &Path) -> io::Result<Option<fs::Permissions>> {
    let read_only = fs::metadata(path)
        .ok()
        .map(|existing| existing.permissions())
        .filter(fs::Permissions::readonly);
    if let Some(original) = &read_only {
        let mut writable = original.clone();
        writable.set_readonly(false);
        fs::set_permissions(path, writable)?;
    }
    Ok(read_only)
}

/// Moves a file that cannot be used to a free `.bad` name beside it, and returns that name.
pub fn set_aside_as_bad(path: &Path) -> std::io::Result<PathBuf> {
    let mut number = 0u64;
    loop {
        let bad = bad_path(path, number);
        match std::fs::symlink_metadata(&bad) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::fs::rename(path, &bad)?;
                return Ok(bad);
            }
            Err(error) => return Err(error),
            Ok(_) => number += 1,
        }
    }
}

fn bad_path(path: &Path, number: u64) -> PathBuf {
    match number {
        0 => with_suffix(path, ".bad"),
        number => with_suffix(path, &format!(".bad.{number}")),
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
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
    fn creates_the_file_and_then_replaces_its_contents_leaving_no_part_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.jpg");

        replace_file(&path, b"old").unwrap();
        replace_file(&path, b"new contents").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"new contents");
        assert!(part_files_in(folder.path()).is_empty());
    }

    #[test]
    fn a_failed_write_returns_the_callers_own_error_and_leaves_the_original_untouched() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("locked.jpg");
        fs::write(&path, b"original bytes").unwrap();
        make_read_only(&path);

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
    fn the_part_file_has_the_originals_unix_mode_before_anything_is_written_into_it() {
        use std::os::unix::fs::PermissionsExt;
        let mode_of = |found: fs::Metadata| found.permissions().mode() & 0o7777;
        let folder = tempfile::tempdir().unwrap();
        for mode in [0o600, 0o444, 0o755] {
            let path = folder.path().join(format!("mode-{mode:o}.jpg"));
            fs::write(&path, b"old").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();

            replace_file_with(&path, |part_file| {
                assert_eq!(mode_of(part_file.metadata()?), mode);
                part_file.write_all(b"new")
            })
            .unwrap();

            assert_eq!(mode_of(fs::metadata(&path).unwrap()), mode);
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

    #[test]
    fn two_writers_at_once_leave_one_complete_version_and_no_part_files() {
        const ROUNDS: usize = 200;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let versions = [vec![b'a'; 64 * 1024], vec![b'b'; 64 * 1024]];
        replace_file(&path, &versions[0]).unwrap();

        std::thread::scope(|scope| {
            for version in &versions {
                scope.spawn(|| {
                    for _ in 0..ROUNDS {
                        let saved = replace_file(&path, version);
                        // Windows may refuse a rename while another handle is on the target
                        assert!(saved.is_ok() || cfg!(windows), "{saved:?}");
                        if let Ok(found) = fs::read(&path) {
                            assert!(versions.contains(&found), "{} bytes", found.len());
                        }
                    }
                });
            }
        });

        assert!(versions.contains(&fs::read(&path).unwrap()));
        assert!(part_files_in(folder.path()).is_empty());
    }

    #[test]
    fn whatever_already_holds_a_part_name_is_left_alone_and_the_save_succeeds() {
        type Occupy = fn(&Path, &Path);
        let occupants: &[Occupy] = &[
            |part_path, _| {
                fs::write(part_path, b"another writer's").unwrap();
                make_read_only(part_path);
            },
            |part_path, _| fs::create_dir(part_path).unwrap(),
            #[cfg(unix)]
            |part_path, bystander| std::os::unix::fs::symlink(bystander, part_path).unwrap(),
        ];
        for occupy in occupants {
            let folder = tempfile::tempdir().unwrap();
            let canonical_folder = fs::canonicalize(folder.path()).unwrap();
            let path = canonical_folder.join("photo.jpg");
            let bystander = canonical_folder.join("bystander");
            fs::write(&path, b"old").unwrap();
            fs::write(&bystander, b"untouched").unwrap();
            let taken = part_path_for(&path, 0);
            occupy(&taken, &bystander);
            let as_it_was = fs::symlink_metadata(&taken).unwrap().file_type();

            let write_new = |part_file: &mut File| part_file.write_all(b"new");
            let only_that_name =
                replace_file_through_a_numbered_part(&path, std::iter::repeat(0), write_new);
            assert!(only_that_name.is_err());
            replace_file_through_a_numbered_part(&path, 0.., write_new).unwrap();

            assert_eq!(fs::read(&path).unwrap(), b"new");
            assert_eq!(fs::read(&bystander).unwrap(), b"untouched");
            assert_eq!(fs::symlink_metadata(&taken).unwrap().file_type(), as_it_was);
            assert_eq!(
                part_files_in(&canonical_folder),
                std::slice::from_ref(&taken)
            );
        }
    }

    #[test]
    fn a_file_whose_name_nearly_fills_the_name_limit_can_be_replaced() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a".repeat(250), "\u{e9}".repeat(125)] {
            let path = folder.path().join(name);
            fs::write(&path, b"old").unwrap();

            replace_file(&path, b"new").unwrap();

            assert_eq!(fs::read(&path).unwrap(), b"new");
        }
    }

    fn make_read_only(path: &Path) {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(path, permissions).unwrap();
    }
}
