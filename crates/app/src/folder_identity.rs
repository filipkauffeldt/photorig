use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(crate) fn plain_folder(path: &Path) -> PathBuf {
    let without_prefix = cull_core::path::without_verbatim_prefix(path);
    let text = without_prefix.to_string_lossy();
    match without_trailing_separators(&text) {
        "" => without_prefix,
        trimmed if is_bare_drive(trimmed) => without_prefix,
        trimmed => PathBuf::from(trimmed),
    }
}

pub(crate) fn same_folder(left: &Path, right: &Path) -> bool {
    comparison_key(left) == comparison_key(right)
}

pub(crate) fn without_duplicates(folders: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    folders
        .into_iter()
        .filter(|folder| seen.insert(comparison_key(folder)))
        .map(|folder| plain_folder(&folder))
        .collect()
}

pub(crate) fn resolved_without_duplicates(
    folders: impl IntoIterator<Item = PathBuf>,
) -> Vec<PathBuf> {
    without_duplicates(
        folders
            .into_iter()
            .map(|folder| crate::state::canonical(&folder)),
    )
}

fn comparison_key(path: &Path) -> String {
    let plain = cull_core::path::without_verbatim_prefix(path);
    let text = plain.to_string_lossy();
    let trimmed = without_trailing_separators(&text);
    match is_windows_style(trimmed) {
        true => trimmed.replace('/', r"\").to_lowercase(),
        false => trimmed.to_owned(),
    }
}

fn without_trailing_separators(text: &str) -> &str {
    text.trim_end_matches(['/', '\\'])
}

fn is_bare_drive(text: &str) -> bool {
    let mut characters = text.chars();
    characters
        .next()
        .is_some_and(|letter| letter.is_ascii_alphabetic())
        && characters.next() == Some(':')
        && characters.next().is_none()
}

fn is_windows_style(text: &str) -> bool {
    let mut characters = text.chars();
    let starts_with_drive = characters
        .next()
        .is_some_and(|letter| letter.is_ascii_alphabetic())
        && characters.next() == Some(':');
    starts_with_drive || text.starts_with(r"\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(texts: &[&str]) -> Vec<PathBuf> {
        texts.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn spellings_of_one_windows_folder_collapse_to_one_entry() {
        let recent = paths(&[r"\\?\C:\x", r"C:\x", r"c:\x\"]);

        assert_eq!(without_duplicates(recent), paths(&[r"C:\x"]));
    }

    #[test]
    fn keeps_the_first_spelling_of_each_folder_and_the_order() {
        let recent = paths(&[
            r"d:\b\",
            r"C:\a",
            r"D:\B",
            "/home/filip/c",
            "/home/filip/c/",
        ]);

        assert_eq!(
            without_duplicates(recent),
            paths(&[r"d:\b", r"C:\a", "/home/filip/c"])
        );
    }

    #[test]
    fn unix_folders_that_differ_only_in_case_stay_apart() {
        let recent = paths(&["/photos/Shoot", "/photos/shoot"]);

        assert_eq!(without_duplicates(recent.clone()), recent);
    }

    #[test]
    fn a_share_path_matches_its_verbatim_form() {
        assert!(same_folder(
            Path::new(r"\\?\UNC\nas\photos\2026"),
            Path::new(r"\\NAS\photos\2026\")
        ));
    }

    #[test]
    fn drive_and_filesystem_roots_keep_their_separator() {
        assert_eq!(plain_folder(Path::new(r"\\?\D:\")), Path::new(r"D:\"));
        assert_eq!(plain_folder(Path::new("/")), Path::new("/"));
        assert!(!same_folder(Path::new(r"D:\"), Path::new(r"E:\")));
    }
}
