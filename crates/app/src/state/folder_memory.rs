use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rune::{TextEdit, Tx};

use super::grid::PlaceInGrid;
use super::{Filter, Search, Selection, State};
use crate::folder_identity::ViewedFolders;

pub(super) const KEPT_FOLDER_VIEWS: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct RememberedPlace {
    pub(super) photo: PathBuf,
    pub(super) screen_y: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct RememberedView {
    pub(super) folders: ViewedFolders,
    pub(super) selected: Vec<PathBuf>,
    pub(super) anchor: Option<PathBuf>,
    pub(super) cursor: Option<PathBuf>,
    pub(super) photos_in_order: Vec<PathBuf>,
    pub(super) compare_panes: Vec<PathBuf>,
    pub(super) filter: Filter,
    pub(super) search_is_open: bool,
    pub(super) place: Option<RememberedPlace>,
}

#[derive(Default)]
pub(super) struct FolderMemory {
    views: Vec<RememberedView>,
}

impl FolderMemory {
    pub(super) fn restored(views: Vec<RememberedView>) -> Self {
        let mut memory = Self::default();
        for view in views {
            memory.keep(view);
        }
        memory
    }

    pub(super) fn views_least_recently_used_first(&self) -> &[RememberedView] {
        &self.views
    }

    pub(super) fn keep(&mut self, view: RememberedView) {
        self.views.retain(|known| known.folders != view.folders);
        self.views.push(view);
        let excess = self.views.len().saturating_sub(KEPT_FOLDER_VIEWS);
        self.views.drain(..excess);
    }

    pub(super) fn forget_views_involving(&mut self, folder: &Path) {
        self.views.retain(|view| !view.folders.involves(folder));
    }

    pub(super) fn view_of(&self, folders: &ViewedFolders) -> Option<&RememberedView> {
        self.views.iter().find(|view| view.folders == *folders)
    }

    pub(super) fn retain_listed(&mut self, can_show: impl Fn(&ViewedFolders) -> bool) {
        self.views.retain(|view| can_show(&view.folders));
    }
}

struct RestoredIndices {
    cursor: usize,
    selection: Selection,
    compare_panes: Vec<usize>,
}

impl State {
    pub(super) fn remember_view_of_the_open_folder(&mut self) {
        let Some(view) = self.view_worth_remembering() else {
            return;
        };
        self.keep_in_memory(view);
    }

    pub(super) fn remember_changes_to_the_open_folder_view(&mut self) -> bool {
        let Some(view) = self.view_worth_remembering() else {
            return false;
        };
        let is_news = self.folder_memory.view_of(&view.folders) != Some(&view);
        if is_news {
            self.keep_in_memory(view);
        }
        is_news
    }

    fn view_worth_remembering(&self) -> Option<RememberedView> {
        let folders = self.listed_open_folders()?;
        Some(self.view_of_the_open_folder(folders))
    }

    pub(super) fn listed_open_folders(&self) -> Option<ViewedFolders> {
        let folders = self.folder.viewed()?;
        self.settings.can_show(&folders).then_some(folders)
    }

    fn keep_in_memory(&mut self, view: RememberedView) {
        self.folder_memory.keep(view);
        let settings = &self.settings;
        self.folder_memory
            .retain_listed(|folders| settings.can_show(folders));
    }

    pub(super) fn forget_views_involving(&mut self, folder: &Path) {
        self.folder_memory.forget_views_involving(folder);
    }

    pub(super) fn carry_the_view_over_to(&mut self, folders: &ViewedFolders) {
        if self.folder_memory.view_of(folders).is_some() {
            return;
        }
        self.keep_in_memory(self.view_as_shown(folders.clone()));
    }

    pub(super) fn restore_view_of_the_open_folder(&mut self, transaction: &mut Tx) {
        self.pending_view = self.remembered_view_of_the_open_folder();
        self.apply_pending_view_once_loaded(transaction);
    }

    pub(crate) fn apply_pending_view_once_loaded(&mut self, transaction: &mut Tx) -> bool {
        if !self.has_read_every_photo() {
            return false;
        }
        let Some(view) = self.pending_view.take() else {
            return false;
        };
        self.search = search_showing(&view);
        self.filter = view.filter.clone();
        match self.cursor_follows_the_first_photo {
            true => self.restore_cursor_and_place(&view, transaction),
            false => self.reorder(transaction),
        }
        true
    }

    fn restore_cursor_and_place(&mut self, view: &RememberedView, transaction: &mut Tx) {
        self.leave_the_cursor_to_the_user();
        self.restore_selection_cursor_and_panes(view);
        self.reorder(transaction);
        self.show_remembered_place(view.place.as_ref(), transaction);
    }

    #[cfg(test)]
    pub(crate) fn is_waiting_to_restore_a_view(&self) -> bool {
        self.pending_view.is_some()
    }

    pub(super) fn has_read_every_photo(&self) -> bool {
        self.facts_awaited == 0 && self.marks_loaded
    }

    fn remembered_view_of_the_open_folder(&self) -> Option<RememberedView> {
        let folders = self.folder.viewed()?;
        self.folder_memory.view_of(&folders).cloned()
    }

    fn view_of_the_open_folder(&self, folders: ViewedFolders) -> RememberedView {
        match self.untouched_pending_view() {
            Some(pending) => pending.clone(),
            None => self.view_as_shown(folders),
        }
    }

    fn untouched_pending_view(&self) -> Option<&RememberedView> {
        (self.pending_view.as_ref()).filter(|_| self.cursor_follows_the_first_photo)
    }

    fn view_as_shown(&self, folders: ViewedFolders) -> RememberedView {
        let path_of = |index: usize| self.records.get(index).map(|record| record.path.clone());
        let unsettled = self.pending_view.as_ref();
        RememberedView {
            folders,
            selected: (self.selection.in_order(&self.order).into_iter())
                .filter_map(path_of)
                .collect(),
            anchor: path_of(self.selection.anchor()),
            cursor: path_of(self.cursor),
            photos_in_order: (self.order.visible().iter().copied())
                .filter_map(path_of)
                .collect(),
            compare_panes: self
                .compare_panes
                .iter()
                .copied()
                .filter_map(path_of)
                .collect(),
            filter: unsettled.map_or_else(|| self.filter.clone(), |view| view.filter.clone()),
            search_is_open: unsettled.map_or(self.search.open, |view| view.search_is_open),
            place: unsettled.map_or_else(|| self.place_to_remember(), |view| view.place.clone()),
        }
    }

    fn place_to_remember(&self) -> Option<RememberedPlace> {
        let place = self.place_to_keep_in_grid()?;
        let record = self.records.get(place.index)?;
        Some(RememberedPlace {
            photo: record.path.clone(),
            screen_y: place.screen_y,
        })
    }

    fn restore_selection_cursor_and_panes(&mut self, view: &RememberedView) {
        let Some(restored) = self.restored_indices(view) else {
            return;
        };
        self.compare_panes = restored.compare_panes;
        self.save_open_field_and_adopt(restored.cursor, restored.selection);
    }

    fn restored_indices(&self, view: &RememberedView) -> Option<RestoredIndices> {
        let index_of_path = self.indices_of_listed_photos_by_path();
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

    pub(super) fn indices_of_listed_photos_by_path(&self) -> HashMap<&Path, usize> {
        (self.records.iter().enumerate())
            .filter(|(index, _)| !self.placeholders.contains(*index))
            .map(|(index, record)| (record.path.as_path(), index))
            .collect()
    }

    fn show_remembered_place(&mut self, place: Option<&RememberedPlace>, transaction: &mut Tx) {
        let Some(place) = place else {
            return;
        };
        match self.index_of_path(&place.photo) {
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
    let neighbours = neighbours_nearest_first(&view.photos_in_order, cursor);
    std::iter::once(cursor).chain(neighbours).find_map(index_of)
}

fn neighbours_nearest_first<'a>(
    photos_in_order: &'a [PathBuf],
    photo: &PathBuf,
) -> impl Iterator<Item = &'a PathBuf> {
    let position = photos_in_order.iter().position(|listed| listed == photo);
    let after = position.map_or(&[][..], |position| &photos_in_order[position + 1..]);
    let before = position.map_or(&[][..], |position| &photos_in_order[..position]);
    after.iter().chain(before.iter().rev())
}

fn search_showing(view: &RememberedView) -> Search {
    Search {
        open: view.search_is_open,
        edit: TextEdit::new(view.filter.search_text.clone()),
    }
}
