use std::fs::File;
use std::path::{Path, PathBuf};

use crate::durable_copy::{self, NamedCopyError};

use super::error::SendError;
use super::options::{DEFAULT_COPY_SUBFOLDER, SendOptions};

pub(crate) fn copy_folder_for(options: &SendOptions, photo: &Path) -> Option<PathBuf> {
    if !options.save_copy {
        return None;
    }
    let chosen = options.save_copy_folder.trim();
    let chosen = Path::new(if chosen.is_empty() {
        DEFAULT_COPY_SUBFOLDER
    } else {
        chosen
    });
    match chosen.is_absolute() {
        true => Some(chosen.to_owned()),
        false => Some(photo.parent()?.join(chosen)),
    }
}

pub(crate) fn save_copy(
    transmitted: &Path,
    folder: &Path,
    file_name: &str,
) -> Result<PathBuf, SendError> {
    check_source_is_readable(transmitted)?;
    create_folder(folder)?;
    durable_copy::copy_to_free_name(transmitted, folder, file_name)
        .map_err(|failure| saved_copy_error(failure, file_name, folder))
}

fn check_source_is_readable(path: &Path) -> Result<(), SendError> {
    File::open(path)
        .map(drop)
        .map_err(|failure| SendError::unreadable(path, failure))
}

fn create_folder(folder: &Path) -> Result<(), SendError> {
    std::fs::create_dir_all(folder).map_err(|failure| SendError::unwritable(folder, failure))
}

fn saved_copy_error(failure: NamedCopyError, file_name: &str, folder: &Path) -> SendError {
    match failure {
        NamedCopyError::NoFreeName { .. } => SendError::NoFreeName {
            file_name: file_name.to_owned(),
            folder: folder.to_owned(),
        },
        NamedCopyError::Unwritable { path, source } => SendError::unwritable(&path, source),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saving_copies() -> SendOptions {
        SendOptions {
            save_copy: true,
            ..SendOptions::default()
        }
    }

    #[test]
    fn nothing_is_copied_unless_asked_for() {
        assert_eq!(
            copy_folder_for(&SendOptions::default(), Path::new("/photos/day/a.jpg")),
            None
        );
    }

    #[test]
    fn the_default_copy_folder_is_a_sent_subfolder_next_to_the_photo() {
        assert_eq!(
            copy_folder_for(&saving_copies(), Path::new("/photos/day/a.jpg")),
            Some(PathBuf::from("/photos/day/sent"))
        );
    }

    #[test]
    fn a_chosen_absolute_folder_is_used_as_it_is_and_a_relative_name_is_a_subfolder() {
        let absolute = SendOptions {
            save_copy_folder: "/backup/sent".into(),
            ..saving_copies()
        };
        let relative = SendOptions {
            save_copy_folder: "web".into(),
            ..saving_copies()
        };

        assert_eq!(
            copy_folder_for(&absolute, Path::new("/photos/day/a.jpg")),
            Some(PathBuf::from("/backup/sent"))
        );
        assert_eq!(
            copy_folder_for(&relative, Path::new("/photos/day/a.jpg")),
            Some(PathBuf::from("/photos/day/web"))
        );
    }

    #[test]
    fn saving_a_copy_never_overwrites_and_adds_suffixes() {
        let folder = tempfile::tempdir().unwrap();
        let transmitted = folder.path().join("temporary.jpg");
        std::fs::write(&transmitted, b"photo").unwrap();
        let sent = folder.path().join("sent");
        std::fs::create_dir_all(&sent).unwrap();
        std::fs::write(sent.join("a.jpg"), b"someone else's file").unwrap();

        let first = save_copy(&transmitted, &sent, "a.jpg").unwrap();
        let second = save_copy(&transmitted, &sent, "a.jpg").unwrap();

        assert_eq!(
            std::fs::read(sent.join("a.jpg")).unwrap(),
            b"someone else's file"
        );
        assert_eq!(first, sent.join("a_1.jpg"));
        assert_eq!(second, sent.join("a_2.jpg"));
        assert_eq!(std::fs::read(&second).unwrap(), b"photo");
    }

    #[test]
    fn a_saved_copy_is_not_at_its_final_name_before_it_is_published() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let folder = tempfile::tempdir().unwrap();
        let transmitted = folder.path().join("temporary.jpg");
        std::fs::write(&transmitted, b"complete photo").unwrap();
        let sent = folder.path().join("sent");
        let observed = sent.clone();
        let observed_before_publish = Arc::new(AtomicBool::new(false));
        let hook_ran = Arc::clone(&observed_before_publish);
        durable_copy::while_publishing_a_copy(move || {
            hook_ran.store(true, Ordering::Relaxed);
            assert!(!observed.join("a.jpg").exists());
            let names: Vec<String> = std::fs::read_dir(&observed)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(names.len(), 1);
            assert!(names[0].ends_with(".part"), "{names:?}");
        });

        let target = save_copy(&transmitted, &sent, "a.jpg").unwrap();

        assert!(observed_before_publish.load(Ordering::Relaxed));
        assert_eq!(target, sent.join("a.jpg"));
        assert_eq!(std::fs::read(&target).unwrap(), b"complete photo");
    }

    #[test]
    fn a_saved_copy_whose_name_is_taken_meanwhile_gets_the_next_number_without_copying_again() {
        let folder = tempfile::tempdir().unwrap();
        let transmitted = folder.path().join("temporary.jpg");
        std::fs::write(&transmitted, b"photo").unwrap();
        let sent = folder.path().join("sent");
        let observed = sent.clone();
        let source = transmitted.clone();
        durable_copy::while_publishing_a_copy(move || {
            std::fs::write(observed.join("a.jpg"), b"someone else's").unwrap();
            std::fs::remove_file(&source).unwrap();
        });

        let target = save_copy(&transmitted, &sent, "a.jpg").unwrap();

        assert_eq!(target, sent.join("a_1.jpg"));
        assert_eq!(
            std::fs::read(sent.join("a.jpg")).unwrap(),
            b"someone else's"
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"photo");
        let mut names: Vec<String> = std::fs::read_dir(&sent)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["a.jpg", "a_1.jpg"]);
    }

    #[test]
    fn a_copy_from_a_missing_source_is_unreadable_and_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let transmitted = folder.path().join("gone.jpg");
        let sent = folder.path().join("sent");

        let failure = save_copy(&transmitted, &sent, "a.jpg").unwrap_err();

        assert!(matches!(
            &failure,
            SendError::Unreadable { path, .. } if path == &transmitted
        ));
        assert!(!sent.exists());
    }

    #[test]
    fn a_copy_into_a_file_instead_of_a_folder_is_unwritable_and_leaves_the_file_alone() {
        let folder = tempfile::tempdir().unwrap();
        let transmitted = folder.path().join("temporary.jpg");
        std::fs::write(&transmitted, b"photo").unwrap();
        let sent = folder.path().join("sent");
        std::fs::write(&sent, b"not a folder").unwrap();

        let failure = save_copy(&transmitted, &sent, "a.jpg").unwrap_err();

        assert!(matches!(
            &failure,
            SendError::Unwritable { path, .. } if path == &sent
        ));
        assert_eq!(std::fs::read(&sent).unwrap(), b"not a folder");
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_that_fails_after_its_part_was_created_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let transmitted = folder.path().join("a-folder-instead-of-a-photo.jpg");
        std::fs::create_dir(&transmitted).unwrap();
        let sent = folder.path().join("sent");

        let failure = save_copy(&transmitted, &sent, "a.jpg").unwrap_err();

        assert!(matches!(
            &failure,
            SendError::Unwritable { path, .. } if path == &sent.join("a.jpg")
        ));
        assert!(std::fs::read_dir(&sent).unwrap().next().is_none());
    }

    #[test]
    fn a_read_only_source_gives_a_writable_sent_copy() {
        let folder = tempfile::tempdir().unwrap();
        let transmitted = folder.path().join("temporary.jpg");
        std::fs::write(&transmitted, b"photo").unwrap();
        let mut permissions = std::fs::metadata(&transmitted).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&transmitted, permissions).unwrap();
        let sent = folder.path().join("sent");

        let target = save_copy(&transmitted, &sent, "a.jpg").unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), b"photo");
        assert!(!std::fs::metadata(&target).unwrap().permissions().readonly());
        assert!(
            std::fs::metadata(&transmitted)
                .unwrap()
                .permissions()
                .readonly()
        );
    }
}
