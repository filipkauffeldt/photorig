use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Seek};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use photorig_ingest::rename_without_replacing;
use photorig_transfer::numbered_file_name;

const PART_SUFFIX: &str = ".part";
const MOST_NAME_ATTEMPTS: u32 = 10_000;
const MOST_COPIES_OF_A_CHANGING_FILE: u32 = 5;

static NEXT_PART_NUMBER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, thiserror::Error)]
pub(crate) enum DurableCopyError {
    #[error("{} appeared while the copy was being written", .0.display())]
    NameTakenMeanwhile(PathBuf),
    #[error(transparent)]
    Failed(#[from] io::Error),
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum NamedCopyError {
    #[error("no free name for {file_name} in {}", photorig_core::path::display_path(.folder))]
    NoFreeName { file_name: String, folder: PathBuf },
    #[error("cannot write {}: {source}", photorig_core::path::display_path(.path))]
    Unwritable { path: PathBuf, source: io::Error },
}

pub(crate) type SyncFolder = fn(&Path) -> Result<(), DurableCopyError>;

pub(crate) fn copy_durably(from: &Path, to: &Path) -> Result<(), DurableCopyError> {
    copy_durably_syncing_with(from, to, sync_folder_of)
}

pub(crate) fn copy_to_free_name(
    from: &Path,
    folder: &Path,
    wanted_name: &str,
) -> Result<PathBuf, NamedCopyError> {
    publish_to_free_name(folder, wanted_name, |part| {
        stage_part(part, |part_file| {
            copy_a_file_that_holds_still(from, part_file).map(drop)
        })
    })
}

// why: a DNG's metadata is written into it in place, and a copy taken meanwhile could mix the
// file before and after
pub(crate) fn copy_a_file_that_holds_still(from: &Path, to: &mut File) -> io::Result<fs::Metadata> {
    for _ in 0..MOST_COPIES_OF_A_CHANGING_FILE {
        let mut source = File::open(from)?;
        let before = source.metadata()?;
        to.rewind()?;
        to.set_len(0)?;
        io::copy(&mut source, to)?;
        #[cfg(test)]
        after_copying_the_contents();
        let after = source.metadata()?;
        if (before.len(), before.modified().ok()) == (after.len(), after.modified().ok()) {
            return Ok(after);
        }
    }
    Err(io::Error::other("it kept changing while it was copied"))
}

pub(crate) fn write_to_free_name(
    folder: &Path,
    wanted_name: &str,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<PathBuf, NamedCopyError> {
    publish_to_free_name(folder, wanted_name, |part| stage_part(part, write))
}

pub(crate) fn move_durably(from: &Path, to: &Path) -> Result<(), DurableCopyError> {
    move_durably_syncing_with(from, to, sync_folder_of)
}

pub(crate) fn copy_durably_syncing_with(
    from: &Path,
    to: &Path,
    sync_folder: SyncFolder,
) -> Result<(), DurableCopyError> {
    let part = unique_part_path_beside(to);
    let part_written = write_part_file(from, &part)
        .map_err(DurableCopyError::from)
        .and_then(|()| publish_without_clobbering(&part, to));
    if part_written.is_err() {
        let _ = remove_even_if_read_only(&part);
        return part_written;
    }
    let made_durable = sync_folder(to);
    if made_durable.is_err() {
        let _ = remove_even_if_read_only(to);
    }
    made_durable
}

pub(crate) fn move_durably_syncing_with(
    from: &Path,
    to: &Path,
    sync_folder: SyncFolder,
) -> Result<(), DurableCopyError> {
    copy_durably_syncing_with(from, to, sync_folder)?;
    let original_removed = remove_even_if_read_only(from);
    if original_removed.is_err() {
        let _ = remove_even_if_read_only(to);
    }
    Ok(original_removed?)
}

pub(crate) fn remove_copy(path: &Path) {
    let _ = remove_even_if_read_only(path);
}

fn publish_to_free_name(
    folder: &Path,
    wanted_name: &str,
    write_part: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<PathBuf, NamedCopyError> {
    let Some((first_target, first_attempt)) = find_free_target(folder, wanted_name, 0)? else {
        return Err(no_free_name(folder, wanted_name));
    };
    let part = unique_part_path_beside(&first_target);
    if let Err(source) = write_part(&part) {
        let _ = remove_even_if_read_only(&part);
        return Err(NamedCopyError::Unwritable {
            path: first_target,
            source,
        });
    }
    #[cfg(test)]
    before_publishing_a_part();
    publish_part_under_free_name(part, first_target, first_attempt, folder, wanted_name)
}

fn find_free_target(
    folder: &Path,
    wanted_name: &str,
    first_attempt: u32,
) -> Result<Option<(PathBuf, u32)>, NamedCopyError> {
    for attempt in first_attempt..MOST_NAME_ATTEMPTS {
        let target = folder.join(numbered_file_name(wanted_name, attempt));
        match target.try_exists() {
            Ok(false) => return Ok(Some((target, attempt))),
            Ok(true) => {}
            Err(source) => {
                return Err(NamedCopyError::Unwritable {
                    path: target,
                    source,
                });
            }
        }
    }
    Ok(None)
}

fn publish_part_under_free_name(
    part: PathBuf,
    mut target: PathBuf,
    mut attempt: u32,
    folder: &Path,
    wanted_name: &str,
) -> Result<PathBuf, NamedCopyError> {
    loop {
        match publish_without_clobbering(&part, &target) {
            Ok(()) => return make_published_copy_durable(target),
            Err(DurableCopyError::NameTakenMeanwhile(_)) => {
                match find_free_target(folder, wanted_name, attempt + 1) {
                    Ok(Some((next_target, next_attempt))) => {
                        target = next_target;
                        attempt = next_attempt;
                    }
                    Ok(None) => {
                        let _ = remove_even_if_read_only(&part);
                        return Err(no_free_name(folder, wanted_name));
                    }
                    Err(failure) => {
                        let _ = remove_even_if_read_only(&part);
                        return Err(failure);
                    }
                }
            }
            Err(failure) => {
                let _ = remove_even_if_read_only(&part);
                return Err(as_unwritable(target, failure));
            }
        }
    }
}

fn make_published_copy_durable(target: PathBuf) -> Result<PathBuf, NamedCopyError> {
    match sync_folder_of(&target) {
        Ok(()) => Ok(target),
        Err(failure) => {
            let _ = remove_even_if_read_only(&target);
            Err(as_unwritable(target, failure))
        }
    }
}

fn as_unwritable(path: PathBuf, failure: DurableCopyError) -> NamedCopyError {
    NamedCopyError::Unwritable {
        path,
        source: durable_error_into_io(failure),
    }
}

fn durable_error_into_io(failure: DurableCopyError) -> io::Error {
    match failure {
        DurableCopyError::Failed(source) => source,
        DurableCopyError::NameTakenMeanwhile(path) => io::Error::new(
            ErrorKind::AlreadyExists,
            format!("{} appeared while it was being copied", path.display()),
        ),
    }
}

fn no_free_name(folder: &Path, wanted_name: &str) -> NamedCopyError {
    NamedCopyError::NoFreeName {
        file_name: wanted_name.to_owned(),
        folder: folder.to_owned(),
    }
}

fn write_part_file(from: &Path, part: &Path) -> io::Result<()> {
    stage_part(part, |part_file| {
        let source_metadata = copy_a_file_that_holds_still(from, part_file)?;
        part_file.set_modified(source_metadata.modified()?)?;
        part_file.set_permissions(source_metadata.permissions())
    })
}

fn stage_part(part: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let mut part_file = create_new_file(part)?;
    write(&mut part_file)?;
    part_file.sync_all()
}

fn create_new_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

fn publish_without_clobbering(part: &Path, final_path: &Path) -> Result<(), DurableCopyError> {
    rename_without_replacing(part, final_path).map_err(|failure| match failure.kind() {
        ErrorKind::AlreadyExists => DurableCopyError::NameTakenMeanwhile(final_path.to_owned()),
        _ => DurableCopyError::Failed(failure),
    })
}

fn remove_even_if_read_only(path: &Path) -> io::Result<()> {
    let flag_to_restore = clear_read_only_flag(path);
    let removed = fs::remove_file(path);
    if let (Err(_), Some(permissions)) = (&removed, flag_to_restore) {
        let _ = fs::set_permissions(path, permissions);
    }
    removed
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_read_only_flag(path: &Path) -> Option<fs::Permissions> {
    let permissions = fs::metadata(path).ok()?.permissions();
    if !permissions.readonly() {
        return None;
    }
    let mut writable = permissions.clone();
    writable.set_readonly(false);
    fs::set_permissions(path, writable).ok()?;
    Some(permissions)
}

#[cfg(not(windows))]
fn clear_read_only_flag(_path: &Path) -> Option<fs::Permissions> {
    None
}

#[cfg(unix)]
fn sync_folder_of(path: &Path) -> Result<(), DurableCopyError> {
    let folder = path.parent().unwrap_or(Path::new("."));
    Ok(File::open(folder).and_then(|opened| opened.sync_all())?)
}

#[cfg(not(unix))]
fn sync_folder_of(_path: &Path) -> Result<(), DurableCopyError> {
    Ok(())
}

fn unique_part_path_beside(final_path: &Path) -> PathBuf {
    let process_id = std::process::id();
    let part_number = NEXT_PART_NUMBER.fetch_add(1, Ordering::Relaxed);
    let file_name = final_path.file_name().unwrap_or_default();
    let mut part_name = file_name.to_os_string();
    part_name.push(format!(".{process_id}-{part_number}{PART_SUFFIX}"));
    final_path.with_file_name(part_name)
}

#[cfg(test)]
thread_local! {
    static AFTER_COPYING_CONTENTS: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
fn after_copying_the_contents() {
    let action = AFTER_COPYING_CONTENTS.with(|slot| slot.borrow_mut().take());
    if let Some(action) = action {
        action();
    }
}

#[cfg(test)]
thread_local! {
    static BEFORE_PUBLISHING_PART: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(crate) fn while_publishing_a_copy(action: impl FnOnce() + 'static) {
    BEFORE_PUBLISHING_PART.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(action));
    });
}

#[cfg(test)]
fn before_publishing_a_part() {
    let action = BEFORE_PUBLISHING_PART.with(|slot| slot.borrow_mut().take());
    if let Some(action) = action {
        action();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, SystemTime};

    fn long_ago() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
    }

    fn source_file(folder: &Path, content: &[u8]) -> PathBuf {
        let path = folder.join("source.NEF");
        fs::write(&path, content).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(long_ago())
            .unwrap();
        path
    }

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_durable_copy_has_the_same_bytes_and_modified_time() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"raw bytes");
        let to = destination.path().join("copy.NEF");

        copy_durably(&from, &to).unwrap();

        assert_eq!(fs::read(&to).unwrap(), b"raw bytes");
        assert_eq!(fs::metadata(&to).unwrap().modified().unwrap(), long_ago());
        assert_eq!(fs::read(&from).unwrap(), b"raw bytes");
        assert_eq!(names_in(destination.path()), ["copy.NEF"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_durable_copy_keeps_the_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"raw bytes");
        fs::set_permissions(&from, fs::Permissions::from_mode(0o640)).unwrap();
        let to = destination.path().join("copy.NEF");

        copy_durably(&from, &to).unwrap();

        let mode = fs::metadata(&to).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }

    #[test]
    fn a_durable_move_removes_the_original_after_the_copy_landed() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"raw bytes");
        let to = destination.path().join("moved.NEF");

        move_durably(&from, &to).unwrap();

        assert_eq!(fs::read(&to).unwrap(), b"raw bytes");
        assert!(!from.exists());
    }

    #[test]
    fn a_name_taken_meanwhile_is_not_overwritten_and_the_original_survives() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"mine");
        let to = destination.path().join("taken.NEF");
        fs::write(&to, b"someone else's").unwrap();

        let failure = move_durably(&from, &to).unwrap_err();

        assert!(matches!(failure, DurableCopyError::NameTakenMeanwhile(_)));
        assert_eq!(fs::read(&to).unwrap(), b"someone else's");
        assert_eq!(fs::read(&from).unwrap(), b"mine");
        assert_eq!(names_in(destination.path()), ["taken.NEF"]);
    }

    #[test]
    fn a_missing_original_fails_and_leaves_nothing_at_the_destination() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let to = destination.path().join("copy.NEF");

        let failure = copy_durably(&folder.path().join("gone.NEF"), &to).unwrap_err();

        assert!(matches!(failure, DurableCopyError::Failed(_)));
        assert!(names_in(destination.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_into_a_read_only_folder_fails_and_the_original_survives() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"mine");
        fs::set_permissions(destination.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let can_still_write = fs::write(destination.path().join("probe"), b"").is_ok();
        let to = destination.path().join("moved.NEF");

        let outcome = move_durably(&from, &to);

        fs::set_permissions(destination.path(), fs::Permissions::from_mode(0o755)).unwrap();
        if can_still_write {
            return;
        }
        assert!(outcome.is_err());
        assert_eq!(fs::read(&from).unwrap(), b"mine");
        assert!(names_in(destination.path()).is_empty());
    }

    fn make_read_only(path: &Path) {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(path, permissions).unwrap();
    }

    fn is_read_only(path: &Path) -> bool {
        fs::metadata(path).unwrap().permissions().readonly()
    }

    #[test]
    fn a_read_only_original_is_copied_and_the_copy_is_read_only_too() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"protected");
        make_read_only(&from);
        let to = destination.path().join("copy.NEF");

        copy_durably(&from, &to).unwrap();

        assert_eq!(fs::read(&to).unwrap(), b"protected");
        assert!(is_read_only(&to));
        assert!(is_read_only(&from));
        assert_eq!(names_in(destination.path()), ["copy.NEF"]);
    }

    #[test]
    fn a_read_only_original_is_moved_and_the_moved_file_is_read_only_too() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"protected");
        make_read_only(&from);
        let to = destination.path().join("moved.NEF");

        move_durably(&from, &to).unwrap();

        assert_eq!(fs::read(&to).unwrap(), b"protected");
        assert!(is_read_only(&to));
        assert!(!from.exists());
        assert_eq!(names_in(destination.path()), ["moved.NEF"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_move_whose_original_cannot_be_deleted_fails_and_leaves_nothing_behind() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"mine");
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let running_as_root = fs::write(folder.path().join("probe"), b"").is_ok();
        let to = destination.path().join("moved.NEF");

        let outcome = move_durably(&from, &to);

        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o755)).unwrap();
        if running_as_root {
            return;
        }
        assert!(matches!(outcome, Err(DurableCopyError::Failed(_))));
        assert_eq!(fs::read(&from).unwrap(), b"mine");
        assert!(names_in(destination.path()).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_move_whose_original_cannot_be_deleted_fails_and_leaves_nothing_behind() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"mine");
        let file_share_read = 1;
        let holding_without_delete_sharing = File::options()
            .read(true)
            .share_mode(file_share_read)
            .open(&from)
            .unwrap();
        let to = destination.path().join("moved.NEF");

        let outcome = move_durably(&from, &to);

        drop(holding_without_delete_sharing);
        assert!(matches!(outcome, Err(DurableCopyError::Failed(_))));
        assert_eq!(fs::read(&from).unwrap(), b"mine");
        assert!(names_in(destination.path()).is_empty());
    }

    fn folder_sync_that_fails(_path: &Path) -> Result<(), DurableCopyError> {
        Err(io::Error::other("the drive stopped answering").into())
    }

    #[test]
    fn a_copy_whose_folder_sync_fails_removes_the_published_copy_and_returns_the_error() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"mine");
        let to = destination.path().join("copy.NEF");

        let failure = copy_durably_syncing_with(&from, &to, folder_sync_that_fails).unwrap_err();

        assert!(failure.to_string().contains("the drive stopped answering"));
        assert_eq!(fs::read(&from).unwrap(), b"mine");
        assert!(names_in(destination.path()).is_empty());
    }

    #[test]
    fn a_move_whose_folder_sync_fails_keeps_the_original_and_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"mine");
        let to = destination.path().join("moved.NEF");

        let failure = move_durably_syncing_with(&from, &to, folder_sync_that_fails).unwrap_err();

        assert!(matches!(failure, DurableCopyError::Failed(_)));
        assert_eq!(fs::read(&from).unwrap(), b"mine");
        assert!(names_in(destination.path()).is_empty());
    }

    #[test]
    fn a_failed_folder_sync_does_not_remove_a_file_someone_else_put_at_the_name() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = source_file(folder.path(), b"mine");
        let to = destination.path().join("taken.NEF");
        fs::write(&to, b"someone else's").unwrap();

        let failure = copy_durably_syncing_with(&from, &to, folder_sync_that_fails).unwrap_err();

        assert!(matches!(failure, DurableCopyError::NameTakenMeanwhile(_)));
        assert_eq!(fs::read(&to).unwrap(), b"someone else's");
    }

    #[test]
    fn a_copy_under_a_free_name_is_not_visible_until_its_part_is_complete() {
        let folder = tempfile::tempdir().unwrap();

        let target = write_to_free_name(folder.path(), "a.jpg", |part_file| {
            assert!(!folder.path().join("a.jpg").exists());
            part_file.write_all(b"the first half")?;
            assert!(!folder.path().join("a.jpg").exists());
            part_file.write_all(b" and the second half")
        })
        .unwrap();

        assert_eq!(target, folder.path().join("a.jpg"));
        assert_eq!(
            fs::read(&target).unwrap(),
            b"the first half and the second half"
        );
        assert_eq!(names_in(folder.path()), ["a.jpg"]);
    }

    #[test]
    fn a_name_taken_while_the_part_is_written_gets_the_next_number() {
        let folder = tempfile::tempdir().unwrap();

        let target = write_to_free_name(folder.path(), "a.jpg", |part_file| {
            fs::write(folder.path().join("a.jpg"), b"someone else's")?;
            part_file.write_all(b"mine")
        })
        .unwrap();

        assert_eq!(target, folder.path().join("a_1.jpg"));
        assert_eq!(
            fs::read(folder.path().join("a.jpg")).unwrap(),
            b"someone else's"
        );
        assert_eq!(fs::read(&target).unwrap(), b"mine");
        assert_eq!(names_in(folder.path()), ["a.jpg", "a_1.jpg"]);
    }

    #[test]
    fn a_failed_write_under_a_free_name_leaves_no_part_or_final_file() {
        let folder = tempfile::tempdir().unwrap();

        let failure = write_to_free_name(folder.path(), "a.jpg", |part_file| {
            part_file.write_all(b"the first half")?;
            Err(io::Error::other("the disk stopped answering"))
        })
        .unwrap_err();

        assert!(matches!(
            failure,
            NamedCopyError::Unwritable { path, .. } if path == folder.path().join("a.jpg")
        ));
        assert!(names_in(folder.path()).is_empty());
    }

    #[test]
    fn takes_a_copy_again_when_the_file_changes_while_it_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("L1000093.DNG");
        fs::write(&source, b"before").unwrap();
        let written_meanwhile = source.clone();
        AFTER_COPYING_CONTENTS.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                fs::write(written_meanwhile, b"after the save").unwrap();
            }));
        });
        let target = folder.path().join("copy.DNG");
        let mut copy = File::create(&target).unwrap();

        copy_a_file_that_holds_still(&source, &mut copy).unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"after the save");
    }
}
