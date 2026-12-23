use std::path::{Path, PathBuf};

use crate::folder_identity::{
    ViewedFolders, plain_folder, resolved_without_duplicates, same_folder, without_duplicates,
};

const VIEWS_KEPT_BEYOND_THE_LISTED_FOLDERS: usize = 8;
pub(crate) const FEWEST_FOLDERS_FOR_ALL: usize = 2;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct FolderHistory {
    pub(crate) recent_folders: Vec<PathBuf>,
    pub(crate) folders_by_recency: Vec<PathBuf>,
    pub(crate) views_by_recency: Vec<ViewedFolders>,
    pub(crate) views_hidden_from_the_switcher: Vec<ViewedFolders>,
}

impl FolderHistory {
    pub(crate) fn with_folders_resolved_and_listed_once(self) -> Self {
        Self {
            recent_folders: resolved_without_duplicates(self.recent_folders),
            folders_by_recency: resolved_without_duplicates(self.folders_by_recency),
            ..self
        }
    }

    pub(crate) fn remember_folder(&mut self, folder: PathBuf) {
        let folder = plain_folder(&folder);
        self.folders_by_recency = self.recency_with_folder_first(&folder);
        if !lists(&self.recent_folders, &folder) {
            self.recent_folders.insert(0, folder.clone());
        }
        self.remember_view(ViewedFolders::one(&folder));
    }

    pub(crate) fn remember_view(&mut self, viewed: ViewedFolders) {
        self.views_hidden_from_the_switcher
            .retain(|hidden| *hidden != viewed);
        self.views_by_recency.retain(|known| *known != viewed);
        self.views_by_recency.insert(0, viewed);
        self.views_by_recency.truncate(self.room_for_views());
    }

    pub(crate) fn views_most_recently_opened_first(&self) -> Vec<ViewedFolders> {
        let mut views: Vec<ViewedFolders> = (self.views_by_recency.iter())
            .filter(|viewed| self.can_show(viewed))
            .cloned()
            .collect();
        for folder in self.folders_most_recently_opened_first() {
            let single = ViewedFolders::one(&folder);
            if !views.contains(&single) {
                views.push(single);
            }
        }
        views
    }

    pub(crate) fn remove_from_the_switcher(&mut self, viewed: &ViewedFolders) {
        match viewed.is_a_set_of_folders() {
            true => self.views_by_recency.retain(|known| known != viewed),
            false => self.hide_from_the_switcher(viewed),
        }
    }

    fn hide_from_the_switcher(&mut self, viewed: &ViewedFolders) {
        if !self.hides_from_the_switcher(viewed) {
            self.views_hidden_from_the_switcher.push(viewed.clone());
        }
    }

    pub(crate) fn hides_from_the_switcher(&self, viewed: &ViewedFolders) -> bool {
        self.views_hidden_from_the_switcher.contains(viewed)
    }

    pub(crate) fn can_show(&self, viewed: &ViewedFolders) -> bool {
        match viewed {
            ViewedFolders::All => self.recent_folders.len() >= FEWEST_FOLDERS_FOR_ALL,
            ViewedFolders::These(set) => {
                !set.is_empty() && set.folders().iter().all(|folder| self.lists_folder(folder))
            }
        }
    }

    fn room_for_views(&self) -> usize {
        self.recent_folders.len() + VIEWS_KEPT_BEYOND_THE_LISTED_FOLDERS
    }

    fn insert_view_after(&mut self, earlier: &ViewedFolders, viewed: ViewedFolders) {
        if self.views_by_recency.contains(&viewed) {
            return;
        }
        let place = (self.views_by_recency.iter())
            .position(|known| known == earlier)
            .map_or(self.views_by_recency.len(), |position| position + 1);
        self.views_by_recency.insert(place, viewed);
    }

    pub(crate) fn lists_folder(&self, folder: &Path) -> bool {
        lists(&self.recent_folders, folder)
    }

    pub(crate) fn remember_subfolders(&mut self, parent: &Path, subfolders_by_name: &[PathBuf]) {
        let unlisted: Vec<PathBuf> = (subfolders_by_name.iter())
            .filter(|folder| !self.lists_folder(folder))
            .cloned()
            .collect();
        self.folders_by_recency = self.recency_with_unlisted_following(parent, subfolders_by_name);
        list_among_their_siblings(&mut self.recent_folders, parent, subfolders_by_name);
        let mut earlier = ViewedFolders::one(parent);
        for subfolder in unlisted {
            let viewed = ViewedFolders::one(&plain_folder(&subfolder));
            self.insert_view_after(&earlier, viewed.clone());
            earlier = viewed;
        }
    }

    pub(crate) fn forget_folder(&mut self, folder: &Path) {
        self.recent_folders
            .retain(|known| !same_folder(known, folder));
        self.folders_by_recency
            .retain(|known| !same_folder(known, folder));
        self.views_by_recency
            .retain(|known| !known.involves(folder));
        self.views_hidden_from_the_switcher
            .retain(|hidden| !hidden.involves(folder));
    }

    pub(crate) fn folders_most_recently_opened_first(&self) -> Vec<PathBuf> {
        let ranked_then_unranked = self.folders_by_recency.iter().chain(&self.recent_folders);
        without_duplicates(ranked_then_unranked.cloned())
            .into_iter()
            .filter(|folder| lists(&self.recent_folders, folder))
            .collect()
    }

    pub(crate) fn view_to_reopen(&self) -> Option<ViewedFolders> {
        self.views_most_recently_opened_first().into_iter().next()
    }

    fn recency_with_folder_first(&self, folder: &Path) -> Vec<PathBuf> {
        let mut by_recency = self.folders_most_recently_opened_first();
        by_recency.retain(|known| !same_folder(known, folder));
        by_recency.insert(0, folder.to_owned());
        by_recency
    }

    fn recency_with_unlisted_following(&self, parent: &Path, folders: &[PathBuf]) -> Vec<PathBuf> {
        let mut by_recency = self.folders_most_recently_opened_first();
        let after_the_parent =
            position_of(&by_recency, parent).map_or(by_recency.len(), |position| position + 1);
        let unlisted: Vec<PathBuf> = folders
            .iter()
            .filter(|folder| !self.lists_folder(folder))
            .map(|folder| plain_folder(folder))
            .collect();
        by_recency.splice(after_the_parent..after_the_parent, unlisted);
        by_recency
    }
}

fn lists(folders: &[PathBuf], wanted: &Path) -> bool {
    position_of(folders, wanted).is_some()
}

fn position_of(folders: &[PathBuf], wanted: &Path) -> Option<usize> {
    folders
        .iter()
        .position(|folder| same_folder(folder, wanted))
}

fn list_among_their_siblings(listed: &mut Vec<PathBuf>, parent: &Path, subfolders: &[PathBuf]) {
    let mut previous = None;
    for subfolder in subfolders {
        let position = position_of(listed, subfolder).unwrap_or_else(|| {
            let free = match previous {
                Some(previous) => previous + 1,
                None => place_of_the_first_subfolder(listed, parent, subfolders),
            };
            listed.insert(free, plain_folder(subfolder));
            free
        });
        previous = Some(position);
    }
}

fn place_of_the_first_subfolder(
    listed: &[PathBuf],
    parent: &Path,
    subfolders: &[PathBuf],
) -> usize {
    let before_a_listed_sibling = subfolders
        .iter()
        .find_map(|subfolder| position_of(listed, subfolder));
    before_a_listed_sibling
        .or_else(|| position_of(listed, parent).map(|position| position + 1))
        .unwrap_or(listed.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_identity::FolderSet;

    #[test]
    fn remembers_each_folder_once_newest_first() {
        let mut history = FolderHistory::default();

        for folder in ["/a", "/b", "/a"] {
            history.remember_folder(folder.into());
        }

        assert_eq!(
            history.recent_folders,
            [PathBuf::from("/b"), PathBuf::from("/a")]
        );
    }

    #[test]
    fn reopens_the_folder_remembered_last_even_when_it_was_already_listed() {
        let mut history = FolderHistory::default();

        for folder in ["/a", "/b", "/a"] {
            history.remember_folder(folder.into());
        }

        assert_eq!(
            history.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/a")))
        );
    }

    #[test]
    fn forgetting_the_folder_remembered_last_falls_back_to_the_newest_listed_one() {
        let mut history = FolderHistory::default();
        for folder in ["/a", "/b", "/c", "/a"] {
            history.remember_folder(folder.into());
        }

        history.forget_folder(Path::new("/a"));

        assert_eq!(
            history.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/c")))
        );
    }

    #[test]
    fn ranks_folders_by_when_they_were_opened_and_keeps_the_listed_order() {
        let mut history = FolderHistory::default();

        for folder in ["/a", "/b", "/c", "/a"] {
            history.remember_folder(folder.into());
        }

        assert_eq!(
            history.folders_most_recently_opened_first(),
            ["/a", "/c", "/b"].map(PathBuf::from)
        );
        assert_eq!(
            history.recent_folders,
            ["/c", "/b", "/a"].map(PathBuf::from)
        );
    }

    #[test]
    fn no_folder_drops_off_however_many_are_opened() {
        let mut history = FolderHistory::default();

        for number in 0..30 {
            history.remember_folder(format!("/{number}").into());
        }

        assert_eq!(history.recent_folders.len(), 30);
        assert_eq!(history.folders_most_recently_opened_first().len(), 30);
        assert!(history.lists_folder(Path::new("/0")));
        assert_eq!(
            history.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/29")))
        );
    }

    fn remembering_subfolders(opened: &[&str], parent: &str, subfolders: &[&str]) -> FolderHistory {
        let mut history = FolderHistory::default();
        for folder in opened {
            history.remember_folder(folder.into());
        }
        let subfolders: Vec<PathBuf> = subfolders.iter().map(PathBuf::from).collect();
        history.remember_subfolders(Path::new(parent), &subfolders);
        history
    }

    #[test]
    fn subfolders_are_listed_after_their_folder_and_rank_just_below_it() {
        let history = remembering_subfolders(&["/old", "/p"], "/p", &["/p/a", "/p/b"]);

        let expected = ["/p", "/p/a", "/p/b", "/old"].map(PathBuf::from);
        assert_eq!(history.recent_folders, expected);
        assert_eq!(history.folders_most_recently_opened_first(), expected);
        assert_eq!(
            history.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/p")))
        );
    }

    #[test]
    fn a_listed_subfolder_stays_put_and_its_new_siblings_are_listed_around_it() {
        let history = remembering_subfolders(&["/p", "/p/b"], "/p", &["/p/a", "/p/b", "/p/c"]);

        assert_eq!(
            history.recent_folders,
            ["/p/a", "/p/b", "/p/c", "/p"].map(PathBuf::from)
        );
        assert_eq!(
            history.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/p/b")))
        );
    }

    #[test]
    fn a_large_tree_is_listed_whole_and_later_folders_join_it() {
        let subfolders: Vec<String> = (0..40).map(|number| format!("/p/{number:02}")).collect();
        let subfolders: Vec<&str> = subfolders.iter().map(String::as_str).collect();
        let mut history = remembering_subfolders(&["/old", "/p"], "/p", &subfolders);

        history.remember_folder("/new".into());

        assert_eq!(history.recent_folders.len(), subfolders.len() + 3);
        assert!(history.lists_folder(Path::new("/old")));
        assert!(history.lists_folder(Path::new("/p/39")));
    }

    #[test]
    fn a_folder_removed_from_the_switcher_stays_hidden_until_it_is_viewed_again() {
        let mut history = FolderHistory::default();
        history.remember_folder("/a".into());
        history.remember_folder("/b".into());
        let first = ViewedFolders::one(Path::new("/a"));

        history.remove_from_the_switcher(&first);
        let hidden_before_viewing = history.hides_from_the_switcher(&first);
        history.remember_folder("/a".into());

        assert!(hidden_before_viewing);
        assert!(!history.hides_from_the_switcher(&first));
        assert!(history.lists_folder(Path::new("/a")));
    }

    #[test]
    fn all_removed_from_the_switcher_stays_hidden_until_it_is_viewed_again() {
        let mut history = FolderHistory::default();
        history.remember_folder("/a".into());
        history.remember_folder("/b".into());
        history.remember_view(ViewedFolders::All);

        history.remove_from_the_switcher(&ViewedFolders::All);
        let hidden_before_viewing = history.hides_from_the_switcher(&ViewedFolders::All);
        history.remember_view(ViewedFolders::All);

        assert!(hidden_before_viewing);
        assert!(!history.hides_from_the_switcher(&ViewedFolders::All));
    }

    #[test]
    fn a_set_removed_from_the_switcher_leaves_the_history_but_not_the_folders() {
        let mut history = FolderHistory::default();
        history.remember_folder("/a".into());
        history.remember_folder("/b".into());
        let both = ViewedFolders::These(FolderSet::of(["/a", "/b"].map(PathBuf::from)));
        history.remember_view(both.clone());

        history.remove_from_the_switcher(&both);

        assert!(!history.views_most_recently_opened_first().contains(&both));
        assert!(!history.hides_from_the_switcher(&both));
        assert_eq!(history.recent_folders.len(), 2);
    }

    #[test]
    fn remembering_a_folder_by_another_spelling_keeps_it_once() {
        let mut history = FolderHistory::default();

        for folder in [r"C:\x", r"\\?\C:\x", r"c:\x\"] {
            history.remember_folder(folder.into());
        }

        assert_eq!(history.recent_folders, [PathBuf::from(r"C:\x")]);
    }

    #[test]
    fn forgetting_a_folder_matches_any_spelling_of_it() {
        let mut history = FolderHistory::default();
        history.remember_folder(r"C:\x".into());
        history.remember_folder(r"C:\y".into());

        history.forget_folder(Path::new(r"\\?\c:\X\"));

        assert_eq!(history.recent_folders, [PathBuf::from(r"C:\y")]);
    }

    #[test]
    fn a_recent_list_with_duplicate_spellings_is_collapsed() {
        let history = FolderHistory {
            recent_folders: [r"\\?\C:\x", r"C:\x", r"c:\x\", r"D:\y"]
                .map(PathBuf::from)
                .into(),
            ..FolderHistory::default()
        };

        let history = history.with_folders_resolved_and_listed_once();

        assert_eq!(
            history.recent_folders,
            [PathBuf::from(r"C:\x"), PathBuf::from(r"D:\y")]
        );
    }
}
