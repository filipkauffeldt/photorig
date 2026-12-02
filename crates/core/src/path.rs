use std::io;
use std::path::{Path, PathBuf};

const VERBATIM_PREFIX: &str = r"\\?\";
const VERBATIM_UNC_PREFIX: &str = r"\\?\UNC\";

pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|resolved| without_verbatim_prefix(&resolved))
}

pub fn without_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match plain_form_of(&text) {
        Some(plain) => PathBuf::from(plain),
        None => path.to_owned(),
    }
}

pub fn display_path(path: &Path) -> String {
    without_verbatim_prefix(path).display().to_string()
}

pub fn drive_designator(path: &Path) -> Option<String> {
    let plain = without_verbatim_prefix(path);
    let text = plain.to_string_lossy();
    let mut characters = text.chars();
    let letter = characters.next().filter(char::is_ascii_alphabetic)?;
    (characters.next() == Some(':')).then(|| format!("{}:", letter.to_ascii_uppercase()))
}

fn plain_form_of(text: &str) -> Option<String> {
    if let Some(share) = text.strip_prefix(VERBATIM_UNC_PREFIX) {
        return Some(format!(r"\\{share}"));
    }
    let drive_path = text.strip_prefix(VERBATIM_PREFIX)?;
    starts_with_drive(drive_path).then(|| drive_path.to_owned())
}

fn starts_with_drive(text: &str) -> bool {
    let mut characters = text.chars();
    characters
        .next()
        .is_some_and(|letter| letter.is_ascii_alphabetic())
        && characters.next() == Some(':')
        && matches!(characters.next(), None | Some('\\' | '/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_the_verbatim_prefix_from_a_drive_path() {
        let plain = without_verbatim_prefix(Path::new(r"\\?\D:\DCIM\100NCD5"));

        assert_eq!(plain, Path::new(r"D:\DCIM\100NCD5"));
    }

    #[test]
    fn strips_the_verbatim_prefix_from_a_bare_drive_root() {
        assert_eq!(display_path(Path::new(r"\\?\D:\")), r"D:\");
        assert_eq!(display_path(Path::new(r"\\?\D:")), "D:");
    }

    #[test]
    fn turns_a_verbatim_unc_path_back_into_a_share_path() {
        let plain = without_verbatim_prefix(Path::new(r"\\?\UNC\nas\photos\2026"));

        assert_eq!(plain, Path::new(r"\\nas\photos\2026"));
    }

    #[test]
    fn leaves_ordinary_and_volume_guid_paths_alone() {
        for path in [
            "/home/filip/photos",
            r"D:\photos",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\photos",
            r"\\?\pipe\name",
        ] {
            assert_eq!(without_verbatim_prefix(Path::new(path)), Path::new(path));
        }
    }

    #[test]
    fn names_the_drive_of_a_windows_path_in_capitals() {
        assert_eq!(
            drive_designator(Path::new(r"\\?\d:\")).as_deref(),
            Some("D:")
        );
        assert_eq!(
            drive_designator(Path::new(r"E:\DCIM")).as_deref(),
            Some("E:")
        );
        assert_eq!(drive_designator(Path::new("/media/filip/CARD")), None);
        assert_eq!(drive_designator(Path::new(r"\\nas\photos")), None);
    }

    #[test]
    fn canonicalizing_a_real_folder_gives_a_path_with_no_prefix() {
        let resolved = canonicalize(&std::env::temp_dir()).unwrap();

        assert!(!resolved.to_string_lossy().starts_with(VERBATIM_PREFIX));
        assert!(resolved.is_dir());
    }
}
