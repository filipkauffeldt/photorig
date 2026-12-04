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

pub(crate) fn names_below(ancestor: &Path, folder: &Path) -> Option<Vec<String>> {
    let (above, is_windows_above) = names_from_the_root(ancestor);
    let (mut below, is_windows_below) = names_from_the_root(folder);
    if is_windows_above != is_windows_below || below.len() <= above.len() {
        return None;
    }
    let same_name = |upper: &String, lower: &String| match is_windows_below {
        true => upper.to_lowercase() == lower.to_lowercase(),
        false => upper == lower,
    };
    let is_inside = above
        .iter()
        .zip(&below)
        .all(|(upper, lower)| same_name(upper, lower));
    is_inside.then(|| below.split_off(above.len()))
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

fn names_from_the_root(path: &Path) -> (Vec<String>, bool) {
    let plain = cull_core::path::without_verbatim_prefix(path);
    let text = plain.to_string_lossy();
    let trimmed = without_trailing_separators(&text);
    let is_windows = is_windows_style(trimmed);
    let separators: &[char] = match is_windows {
        true => &['/', '\\'],
        false => &['/'],
    };
    let names = trimmed.split(separators).map(str::to_owned).collect();
    (names, is_windows)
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

    fn below(ancestor: &str, folder: &str) -> Option<Vec<String>> {
        names_below(Path::new(ancestor), Path::new(folder))
    }

    #[test]
    fn a_windows_folder_is_inside_another_whatever_the_case_separators_or_prefix() {
        assert_eq!(
            below(r"c:\photos\Match\", r"\\?\C:/Photos/match/Edits\web"),
            Some(vec!["Edits".to_owned(), "web".to_owned()])
        );
        assert_eq!(
            below(r"\\NAS\photos", r"\\?\UNC\nas\Photos\2026"),
            Some(vec!["2026".to_owned()])
        );
        assert_eq!(below(r"D:\", r"d:\DCIM"), Some(vec!["DCIM".to_owned()]));
    }

    #[test]
    fn a_unix_folder_is_inside_another_only_with_the_same_case() {
        assert_eq!(
            below("/photos/match/", "/photos/match/Export"),
            Some(vec!["Export".to_owned()])
        );
        assert_eq!(below("/", "/photos"), Some(vec!["photos".to_owned()]));
        assert_eq!(below("/photos/Match", "/photos/match/Export"), None);
    }

    #[test]
    fn a_folder_is_not_inside_itself_a_namesake_prefix_or_its_own_child() {
        assert_eq!(below("/photos/match", "/photos/match/"), None);
        assert_eq!(below("/photos/match", "/photos/match 2"), None);
        assert_eq!(below("/photos/match/Export", "/photos/match"), None);
        assert_eq!(below(r"C:\match", r"D:\match\Export"), None);
        assert_eq!(below("/", r"\\nas\photos"), None);
    }

    #[test]
    fn drive_and_filesystem_roots_keep_their_separator() {
        assert_eq!(plain_folder(Path::new(r"\\?\D:\")), Path::new(r"D:\"));
        assert_eq!(plain_folder(Path::new("/")), Path::new("/"));
        assert!(!same_folder(Path::new(r"D:\"), Path::new(r"E:\")));
    }
}
