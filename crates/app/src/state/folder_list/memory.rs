use std::path::PathBuf;
use std::sync::Arc;

use rune::Tx;

use super::super::grid::PlaceInGrid;
use super::super::{Filter, Photos, Selection, State};
use super::FolderList;
use crate::folder_identity::ViewedFolders;

pub(crate) const KEPT_FOLDER_VIEWS: usize = 200;
const PHOTOS_KEPT_ON_EACH_SIDE_OF_THE_CURSOR: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RememberedPlace {
    pub(in crate::state) photo: PathBuf,
    pub(in crate::state) screen_y: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RememberedView {
    pub(in crate::state) folders: ViewedFolders,
    pub(in crate::state) selected: Vec<PathBuf>,
    pub(in crate::state) anchor: Option<PathBuf>,
    pub(in crate::state) cursor: Option<PathBuf>,
    pub(in crate::state) photos_around_the_cursor: Vec<PathBuf>,
    pub(in crate::state) compare_panes: Vec<PathBuf>,
    pub(in crate::state) filter: Filter,
    pub(in crate::state) search_is_open: bool,
    pub(in crate::state) place: Option<RememberedPlace>,
}

#[derive(Default)]
pub(super) struct FolderMemory {
    views: Vec<Arc<RememberedView>>,
    unsaved: Vec<Arc<RememberedView>>,
}

impl FolderMemory {
    pub(in crate::state) fn restored(views: Vec<RememberedView>) -> Self {
        let mut memory = Self::default();
        for view in views {
            memory.keep(view);
        }
        memory.unsaved.clear();
        memory
    }

    pub(in crate::state) fn take_unsaved_views(&mut self) -> Option<Vec<Arc<RememberedView>>> {
        (!self.unsaved.is_empty()).then(|| std::mem::take(&mut self.unsaved))
    }

    pub(in crate::state) fn keep(&mut self, view: RememberedView) {
        if self.views.last().is_some_and(|latest| **latest == view) {
            return;
        }
        self.views.retain(|known| known.folders != view.folders);
        self.unsaved.retain(|known| known.folders != view.folders);
        let view = Arc::new(view);
        self.unsaved.push(view.clone());
        self.views.push(view);
        let excess = self.views.len().saturating_sub(KEPT_FOLDER_VIEWS);
        self.views.drain(..excess);
    }

    pub(in crate::state) fn view_of(&self, folders: &ViewedFolders) -> Option<&RememberedView> {
        let view = self.views.iter().find(|view| view.folders == *folders)?;
        Some(view)
    }
}

impl FolderList {
    pub(in crate::state) fn remembered_view_of(
        &self,
        folders: &ViewedFolders,
    ) -> Option<&RememberedView> {
        self.memory.view_of(folders)
    }

    pub(in crate::state) fn remember_view(&mut self, view: RememberedView) {
        self.memory.keep(view);
    }

    pub(in crate::state) fn take_unsaved_views(&mut self) -> Option<Vec<Arc<RememberedView>>> {
        self.memory.take_unsaved_views()
    }

    pub(super) fn restore_the_folder_views(&mut self, views: Vec<RememberedView>) {
        self.memory = FolderMemory::restored(views);
    }
}

struct RestoredIndices {
    cursor: usize,
    selection: Selection,
    compare_panes: Vec<usize>,
}

impl State {
    pub(in crate::state) fn remember_view_of_the_open_folder(&mut self) {
        let Some(view) = self.view_worth_remembering() else {
            return;
        };
        self.folder_list.remember_view(view);
    }

    pub(in crate::state) fn remember_changes_to_the_open_folder_view(&mut self) -> bool {
        let Some(view) = self.view_worth_remembering() else {
            return false;
        };
        let is_news = self.folder_list.remembered_view_of(&view.folders) != Some(&view);
        if is_news {
            self.folder_list.remember_view(view);
        }
        is_news
    }

    fn view_worth_remembering(&self) -> Option<RememberedView> {
        let folders = self.listed_open_folders()?;
        Some(self.view_of_the_open_folder(folders))
    }

    pub(in crate::state) fn listed_open_folders(&self) -> Option<ViewedFolders> {
        let folders = self.folder.viewed()?;
        (self.folder_list.history.can_show(&folders)).then_some(folders)
    }

    pub(in crate::state) fn carry_the_view_over_to(&mut self, folders: &ViewedFolders) {
        if self.folder_list.remembered_view_of(folders).is_some() {
            return;
        }
        let view = self.view_as_shown(folders.clone());
        self.folder_list.remember_view(view);
    }

    pub(in crate::state) fn restore_view_of_the_open_folder(&mut self, transaction: &mut Tx) {
        let remembered = self.remembered_view_of_the_open_folder();
        self.browsing.wait_to_restore(remembered);
        if self.can_scroll_the_grid() {
            self.apply_pending_view_once_loaded(transaction);
        }
    }

    // why: Rune has no transaction before the first frame, so a scroll made while starting is lost
    fn can_scroll_the_grid(&self) -> bool {
        self.waker.is_some() || self.loader.decodes_inline()
    }

    pub(crate) fn apply_pending_view_once_loaded(&mut self, transaction: &mut Tx) -> bool {
        if !self.photos.has_read_every_photo() {
            return false;
        }
        let Some(view) = self.browsing.show_filter_of_the_pending_view() else {
            return false;
        };
        match self.browsing.cursor_follows_the_first_photo() {
            true => self.restore_cursor_and_place(&view, transaction),
            false => self.reorder(transaction),
        }
        true
    }

    fn restore_cursor_and_place(&mut self, view: &RememberedView, transaction: &mut Tx) {
        let scrolled_to = (!self.browsing.shows_the_untouched_top())
            .then(|| self.place_to_keep_while_refreshing())
            .flatten();
        self.browsing.leave_the_cursor_to_the_user();
        self.restore_selection_cursor_and_panes(view);
        self.reorder(transaction);
        match scrolled_to {
            Some(place) => self.keep_place_in_grid(place, transaction),
            None => self.show_remembered_place(view.place.as_ref(), transaction),
        }
    }

    fn remembered_view_of_the_open_folder(&self) -> Option<RememberedView> {
        let folders = self.folder.viewed()?;
        self.folder_list.remembered_view_of(&folders).cloned()
    }

    fn view_of_the_open_folder(&self, folders: ViewedFolders) -> RememberedView {
        match self.browsing.untouched_pending_view() {
            Some(pending) => pending.clone(),
            None => self.view_as_shown(folders),
        }
    }

    fn view_as_shown(&self, folders: ViewedFolders) -> RememberedView {
        let path_of = |index: usize| self.photos.record(index).map(|record| record.path.clone());
        let unsettled = self.browsing.pending_view();
        RememberedView {
            folders,
            selected: (self
                .browsing
                .selection()
                .in_order(self.browsing.order())
                .into_iter())
            .filter_map(path_of)
            .collect(),
            anchor: path_of(self.browsing.selection().anchor()),
            cursor: path_of(self.browsing.cursor()),
            photos_around_the_cursor: (visible_around(
                self.browsing.order().visible(),
                self.browsing.cursor(),
            )
            .iter()
            .copied())
            .filter_map(path_of)
            .collect(),
            compare_panes: self
                .browsing
                .compare_panes()
                .iter()
                .copied()
                .filter_map(path_of)
                .collect(),
            filter: unsettled.map_or_else(
                || self.browsing.filter().clone(),
                |view| view.filter.clone(),
            ),
            search_is_open: unsettled
                .map_or(self.browsing.search().is_open(), |view| view.search_is_open),
            place: unsettled.map_or_else(|| self.place_to_remember(), |view| view.place.clone()),
        }
    }

    fn place_to_remember(&self) -> Option<RememberedPlace> {
        let place = self.place_to_keep_in_grid()?;
        let record = self.photos.record(place.index)?;
        Some(RememberedPlace {
            photo: record.path.clone(),
            screen_y: place.screen_y,
        })
    }

    fn restore_selection_cursor_and_panes(&mut self, view: &RememberedView) {
        let Some(restored) = restored_indices(&self.photos, view) else {
            return;
        };
        self.browsing.restore_compare_panes(restored.compare_panes);
        self.save_open_field_and_adopt(restored.cursor, restored.selection);
    }

    fn show_remembered_place(&mut self, place: Option<&RememberedPlace>, transaction: &mut Tx) {
        let Some(place) = place else {
            return;
        };
        match self.photos.index_of_path(&place.photo) {
            Some(index) => self.keep_place_in_grid(
                PlaceInGrid {
                    index,
                    screen_y: place.screen_y,
                },
                transaction,
            ),
            None => self.reveal_cursor_in_grid(transaction),
        }
    }
}

fn cursor_to_restore(
    view: &RememberedView,
    index_of: &impl Fn(&PathBuf) -> Option<usize>,
) -> Option<usize> {
    let cursor = view.cursor.as_ref()?;
    let neighbours = neighbours_nearest_first(&view.photos_around_the_cursor, cursor);
    std::iter::once(cursor).chain(neighbours).find_map(index_of)
}

fn visible_around(visible: &[usize], cursor: usize) -> &[usize] {
    let position = visible
        .iter()
        .position(|&photo| photo == cursor)
        .unwrap_or(0);
    let first = position.saturating_sub(PHOTOS_KEPT_ON_EACH_SIDE_OF_THE_CURSOR);
    let end = (position + PHOTOS_KEPT_ON_EACH_SIDE_OF_THE_CURSOR + 1).min(visible.len());
    &visible[first..end]
}

fn neighbours_nearest_first<'a>(
    photos_around_the_cursor: &'a [PathBuf],
    photo: &PathBuf,
) -> impl Iterator<Item = &'a PathBuf> {
    let position = photos_around_the_cursor
        .iter()
        .position(|listed| listed == photo);
    let after = position.map_or(&[][..], |position| {
        &photos_around_the_cursor[position + 1..]
    });
    let before = position.map_or(&[][..], |position| &photos_around_the_cursor[..position]);
    after.iter().chain(before.iter().rev())
}

fn restored_indices(photos: &Photos, view: &RememberedView) -> Option<RestoredIndices> {
    let index_of_path = photos.indices_of_listed_photos_by_path();
    let index_of = |path: &PathBuf| index_of_path.get(path.as_path()).copied();
    let cursor = cursor_to_restore(view, &index_of)?;
    let members: Vec<usize> = view.selected.iter().filter_map(index_of).collect();
    let anchor = view.anchor.as_ref().and_then(index_of).unwrap_or(cursor);
    let selection = match view.selected.is_empty() || !members.is_empty() {
        true => Selection::of_members_and_anchor(members, anchor),
        false => Selection::only(cursor),
    };
    Some(RestoredIndices {
        cursor,
        selection,
        compare_panes: view.compare_panes.iter().filter_map(index_of).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: usize = 2 * PHOTOS_KEPT_ON_EACH_SIDE_OF_THE_CURSOR + 1;

    fn visible_photos(count: usize) -> Vec<usize> {
        (0..count).collect()
    }

    #[test]
    fn keeps_the_cursor_and_a_hundred_photos_on_each_side_of_it() {
        let visible = visible_photos(1_000);

        let kept = visible_around(&visible, 500);

        assert_eq!(kept.len(), WINDOW);
        assert_eq!((kept[0], kept[WINDOW - 1]), (400, 600));
    }

    #[test]
    fn keeps_fewer_photos_at_either_end_of_the_folder() {
        let visible = visible_photos(1_000);

        assert_eq!(visible_around(&visible, 0).len(), 101);
        assert_eq!(visible_around(&visible, 999).len(), 101);
    }

    #[test]
    fn keeps_the_start_of_the_folder_when_the_cursor_is_not_listed() {
        let visible = visible_photos(1_000);

        let kept = visible_around(&visible, 5_000);

        assert_eq!(kept, &visible[..101]);
    }

    #[test]
    fn keeps_a_short_folder_whole() {
        let visible = visible_photos(5);

        assert_eq!(visible_around(&visible, 2), &visible[..]);
    }
}
