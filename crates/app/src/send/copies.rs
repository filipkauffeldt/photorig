use std::fs::File;
use std::path::{Path, PathBuf};

use photorig_transfer::numbered_file_name;

use super::error::SendError;
use super::options::{DEFAULT_COPY_SUBFOLDER, SendOptions};

const MOST_NAME_ATTEMPTS: u32 = 10_000;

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
    let mut source =
        File::open(transmitted).map_err(|failure| SendError::unreadable(transmitted, failure))?;
    let (mut copy, target) = create_without_overwriting(folder, file_name)?;
    match std::io::copy(&mut source, &mut copy) {
        Ok(_) => Ok(target),
        Err(failure) => {
            drop(copy);
            std::fs::remove_file(&target).ok();
            Err(SendError::unwritable(&target, failure))
        }
    }
}

pub(crate) fn create_without_overwriting(
    folder: &Path,
    wanted_name: &str,
) -> Result<(File, PathBuf), SendError> {
    std::fs::create_dir_all(folder).map_err(|failure| SendError::unwritable(folder, failure))?;
    for attempt in 0..MOST_NAME_ATTEMPTS {
        let target = folder.join(numbered_file_name(wanted_name, attempt));
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target);
        match created {
            Ok(file) => return Ok((file, target)),
            Err(failure) if failure.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(failure) => return Err(SendError::unwritable(&target, failure)),
        }
    }
    Err(SendError::NoFreeName {
        file_name: wanted_name.to_owned(),
        folder: folder.to_owned(),
    })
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
}
