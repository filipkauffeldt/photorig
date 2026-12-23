use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Eq)]
pub(crate) struct FolderSet {
    sorted: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedViewedFolders", into = "SavedViewedFolders")]
pub(crate) enum ViewedFolders {
    These(FolderSet),
    All,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SavedViewedFolders {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    all: bool,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "crate::saved_path::list"
    )]
    folders: Vec<PathBuf>,
}

impl FolderSet {
    pub(crate) fn of(folders: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut sorted = without_duplicates(folders);
        sorted.sort_by_cached_key(|folder| comparison_key(folder));
        Self { sorted }
    }

    pub(crate) fn one(folder: &Path) -> Self {
        Self::of([folder.to_owned()])
    }

    pub(crate) fn folders(&self) -> &[PathBuf] {
        &self.sorted
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.sorted.is_empty()
    }

    pub(crate) fn single(&self) -> Option<&Path> {
        match self.sorted.as_slice() {
            [only] => Some(only),
            _ => None,
        }
    }

    pub(crate) fn contains(&self, folder: &Path) -> bool {
        self.sorted.iter().any(|member| same_folder(member, folder))
    }

    pub(crate) fn without(&self, folder: &Path) -> Self {
        Self::of(
            (self.sorted.iter())
                .filter(|member| !same_folder(member, folder))
                .cloned(),
        )
    }
}

impl PartialEq for FolderSet {
    fn eq(&self, other: &Self) -> bool {
        self.sorted.len() == other.sorted.len()
            && (self.sorted.iter().zip(&other.sorted)).all(|(left, right)| same_folder(left, right))
    }
}

impl ViewedFolders {
    pub(crate) fn one(folder: &Path) -> Self {
        ViewedFolders::These(FolderSet::one(folder))
    }

    pub(crate) fn single(&self) -> Option<&Path> {
        match self {
            ViewedFolders::These(set) => set.single(),
            ViewedFolders::All => None,
        }
    }

    // NUL separates the folders because no file system allows it in a path.
    pub(crate) fn identity(&self) -> String {
        match self {
            ViewedFolders::These(set) => (set.folders().iter())
                .map(|folder| comparison_key(folder))
                .collect::<Vec<_>>()
                .join("\0"),
            ViewedFolders::All => "*".into(),
        }
    }

    pub(crate) fn is_a_set_of_folders(&self) -> bool {
        match self {
            ViewedFolders::These(set) => set.single().is_none(),
            ViewedFolders::All => false,
        }
    }

    pub(crate) fn involves(&self, folder: &Path) -> bool {
        match self {
            ViewedFolders::These(set) => set.contains(folder),
            ViewedFolders::All => false,
        }
    }
}

impl From<SavedViewedFolders> for ViewedFolders {
    fn from(saved: SavedViewedFolders) -> Self {
        match saved.all {
            true => ViewedFolders::All,
            false => ViewedFolders::These(FolderSet::of(saved.folders)),
        }
    }
}

impl From<ViewedFolders> for SavedViewedFolders {
    fn from(viewed: ViewedFolders) -> Self {
        match viewed {
            ViewedFolders::These(set) => SavedViewedFolders {
                all: false,
                folders: set.sorted,
            },
            ViewedFolders::All => SavedViewedFolders {
                all: true,
                folders: Vec::new(),
            },
        }
    }
}

pub(crate) fn plain_folder(path: &Path) -> PathBuf {
    let without_prefix = photorig_core::path::without_verbatim_prefix(path);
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

pub(crate) struct NamesFromTheRoot {
    as_spelled: Vec<String>,
    as_compared: Vec<String>,
    is_windows: bool,
}

impl NamesFromTheRoot {
    pub(crate) fn of(folder: &Path) -> Self {
        let plain = photorig_core::path::without_verbatim_prefix(folder);
        let text = plain.to_string_lossy();
        let trimmed = without_trailing_separators(&text);
        let is_windows = is_windows_style(trimmed);
        let separators: &[char] = match is_windows {
            true => &['/', '\\'],
            false => &['/'],
        };
        let as_spelled: Vec<String> = trimmed.split(separators).map(str::to_owned).collect();
        let as_compared = match is_windows {
            true => as_spelled.iter().map(|name| name.to_lowercase()).collect(),
            false => as_spelled.clone(),
        };
        Self {
            as_spelled,
            as_compared,
            is_windows,
        }
    }

    pub(crate) fn below(&self, ancestor: &Self) -> Option<&[String]> {
        let depth_of_the_ancestor = ancestor.as_compared.len();
        let is_inside = self.is_windows == ancestor.is_windows
            && self.as_compared.len() > depth_of_the_ancestor
            && self.as_compared.starts_with(&ancestor.as_compared);
        is_inside.then(|| &self.as_spelled[depth_of_the_ancestor..])
    }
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
    let plain = photorig_core::path::without_verbatim_prefix(path);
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
        let recent = paths(&[r"d:\b\", r"C:\a", r"D:\B", "/home/user/c", "/home/user/c/"]);

        assert_eq!(
            without_duplicates(recent),
            paths(&[r"d:\b", r"C:\a", "/home/user/c"])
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
        NamesFromTheRoot::of(Path::new(folder))
            .below(&NamesFromTheRoot::of(Path::new(ancestor)))
            .map(<[String]>::to_vec)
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
    fn a_set_of_folders_is_the_same_whatever_order_or_spelling_it_was_given_in() {
        let picked = FolderSet::of(paths(&["/b", "/a/", "/c", "/a"]));

        assert_eq!(picked.folders(), paths(&["/a", "/b", "/c"]));
        assert_eq!(picked, FolderSet::of(paths(&["/c", "/b", "/a"])));
        assert_ne!(picked, FolderSet::of(paths(&["/a", "/b"])));
    }

    #[test]
    fn a_viewed_set_survives_a_trip_through_toml_and_all_is_its_own_entry() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Views {
            views: Vec<ViewedFolders>,
        }
        let views = Views {
            views: vec![
                ViewedFolders::These(FolderSet::of(paths(&["/b", "/a"]))),
                ViewedFolders::All,
                ViewedFolders::one(Path::new("/c")),
            ],
        };

        let read_back: Views = toml::from_str(&toml::to_string(&views).unwrap()).unwrap();

        assert_eq!(read_back, views);
    }

    #[test]
    fn drive_and_filesystem_roots_keep_their_separator() {
        assert_eq!(plain_folder(Path::new(r"\\?\D:\")), Path::new(r"D:\"));
        assert_eq!(plain_folder(Path::new("/")), Path::new("/"));
        assert!(!same_folder(Path::new(r"D:\"), Path::new(r"E:\")));
    }
}
