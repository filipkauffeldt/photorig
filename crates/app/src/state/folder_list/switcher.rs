use std::cmp::Ordering;
use std::path::Path;
use std::sync::Arc;

use photorig_core::path::display_path;
use rune::Tx;

use super::super::{Folder, Overlay, Photos, SettingsTab, State};
use super::list::{ALL_FOLDERS, names_of};
use super::{FolderList, FolderRow};
use crate::folder_identity::{ViewedFolders, same_folder};
use crate::loader::{CoverRequest, CoverTiles, KnownCaptureTimes};
use crate::settings::Sorting;

const FEWEST_FOLDERS_TO_SWITCH_BETWEEN: usize = 2;
pub(crate) const FOLDER_SWITCHER: &str = "folder-switcher";

pub(crate) fn switcher_card_key(position: usize) -> String {
    format!("switch-folder{position}")
}

pub(crate) fn switcher_card_removal_key(position: usize) -> String {
    format!("remove-switch-folder{position}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitcherStep {
    Forward,
    Backward,
}

pub(crate) struct SwitcherCard {
    pub(crate) folders: ViewedFolders,
    pub(crate) name: String,
    pub(crate) paths: String,
    pub(crate) photo_count: Option<usize>,
    pub(crate) tiles: Option<CoverTiles>,
    cover: Option<CoverRequest>,
}

#[derive(Default)]
pub(super) struct FolderSwitcher {
    cards: Vec<SwitcherCard>,
    selected: usize,
}

impl FolderSwitcher {
    fn step(&mut self, step: SwitcherStep) {
        let count = self.cards.len();
        let places_ahead = match step {
            SwitcherStep::Forward => 1,
            SwitcherStep::Backward => count - 1,
        };
        self.selected = (self.selected + places_ahead) % count;
    }

    fn take_card(&mut self, position: usize) -> SwitcherCard {
        let taken = self.cards.remove(position);
        self.selected = selection_after_taking(self.selected, position, self.cards.len());
        taken
    }
}

impl FolderList {
    pub(crate) fn switcher_cards(&self) -> &[SwitcherCard] {
        &self.switcher.cards
    }

    pub(crate) fn switcher_selected(&self) -> usize {
        self.switcher.selected
    }

    pub(crate) fn switcher_card_at(&self, position: usize) -> Option<&SwitcherCard> {
        self.switcher.cards.get(position)
    }

    pub(in crate::state) fn show_the_switcher(
        &mut self,
        cards: Vec<SwitcherCard>,
        selected: usize,
    ) {
        self.switcher = FolderSwitcher { cards, selected };
    }

    pub(crate) fn step_through_the_switcher(&mut self, step: SwitcherStep) {
        self.switcher.step(step);
    }

    fn take_switcher_card(&mut self, position: usize) -> SwitcherCard {
        self.switcher.take_card(position)
    }

    #[cfg(test)]
    pub(crate) fn stage_switcher_selection(&mut self, selected: usize) {
        self.switcher.selected = selected;
    }

    fn cover_cards(
        &mut self,
        cards: &mut [SwitcherCard],
        decode_inline: bool,
        open_folder_capture_times: impl Fn(&Path) -> Option<KnownCaptureTimes>,
    ) {
        let (positions, requests): (Vec<usize>, Vec<CoverRequest>) = (cards.iter())
            .enumerate()
            .filter_map(|(position, card)| Some((position, card.cover.clone()?)))
            .unzip();
        let session = &self.session_readings;
        let capture_times_read_so_far = |folder: &Path| {
            open_folder_capture_times(folder).unwrap_or_else(|| session.capture_times_of(folder))
        };
        let tiles = self
            .covers
            .tiles_for(&requests, decode_inline, capture_times_read_so_far);
        for (position, tiles) in positions.into_iter().zip(tiles) {
            cards[position].tiles = Some(tiles);
        }
    }

    fn refresh_covers_of_remaining_switcher_cards(
        &mut self,
        decode_inline: bool,
        open_folder_capture_times: impl Fn(&Path) -> Option<KnownCaptureTimes>,
    ) {
        let mut cards = std::mem::take(&mut self.switcher.cards);
        self.cover_cards(&mut cards, decode_inline, open_folder_capture_times);
        self.switcher.cards = cards;
    }
}

impl State {
    pub(crate) fn open_folder_switcher(&mut self, step: SwitcherStep, transaction: &mut Tx) {
        let views = self.views_the_switcher_would_show();
        if views.len() < FEWEST_FOLDERS_TO_SWITCH_BETWEEN {
            return;
        }
        let selected = self.first_selected_card(&views, step);
        let cards = self.covered_switcher_cards(views);
        self.leave_menus_and_text_fields(transaction);
        self.folder_list.show_the_switcher(cards, selected);
        self.overlay.top = Overlay::FolderSwitcher;
    }

    pub(crate) fn refresh_the_switcher_preview(&mut self) {
        let Overlay::Settings(window) = &self.overlay.top else {
            return;
        };
        let cards = match window.tab == SettingsTab::Display {
            true => self.cards_the_switcher_would_show_now(),
            false => Vec::new(),
        };
        if let Some(window) = self.overlay.settings_window_mut() {
            window.switcher_preview = cards;
        }
    }

    fn cards_the_switcher_would_show_now(&mut self) -> Vec<SwitcherCard> {
        let views = self.views_the_switcher_would_show();
        match views.len() < FEWEST_FOLDERS_TO_SWITCH_BETWEEN {
            true => Vec::new(),
            false => self.covered_switcher_cards(views),
        }
    }

    fn views_the_switcher_would_show(&mut self) -> Vec<ViewedFolders> {
        self.probe_and_refresh_recent_folders();
        self.views_to_switch_between()
    }

    fn covered_switcher_cards(&mut self, views: Vec<ViewedFolders>) -> Vec<SwitcherCard> {
        let mut cards = self.cards_for_views(views);
        let (folder, photos) = (&self.folder, &self.photos);
        self.folder_list
            .cover_cards(&mut cards, self.loader.decodes_inline(), |covered| {
                capture_times_read_in_the_open_folder(folder, photos, covered)
            });
        cards
    }

    pub(crate) fn remove_selected_switcher_card(&mut self) {
        let selected = self.folder_list.switcher_selected();
        self.remove_switcher_card(selected);
    }

    pub(crate) fn remove_switcher_card(&mut self, position: usize) {
        let removable = self
            .folder_list
            .switcher_card_at(position)
            .is_some_and(|card| !self.folder.is_the_open_view(card));
        if !removable {
            return;
        }
        let removed = self.folder_list.take_switcher_card(position);
        self.folder_list
            .history
            .remove_from_the_switcher(&removed.folders);
        self.save_folder_history();
        match self.folder_list.switcher_cards().is_empty() {
            true => self.close_overlay(),
            false => {
                let (folder, photos) = (&self.folder, &self.photos);
                self.folder_list.refresh_covers_of_remaining_switcher_cards(
                    self.loader.decodes_inline(),
                    |covered| capture_times_read_in_the_open_folder(folder, photos, covered),
                );
            }
        }
    }

    pub(crate) fn switch_to_selected_folder(&mut self, transaction: &mut Tx) {
        let selected = self.folder_list.switcher_selected();
        self.switch_to_folder_card(selected, transaction);
    }

    pub(crate) fn switch_to_folder_card(&mut self, position: usize, transaction: &mut Tx) {
        let Some(card) = self.folder_list.switcher_card_at(position) else {
            return;
        };
        let chosen = card.folders.clone();
        self.close_overlay();
        if !self.folder.views(&chosen) {
            self.open_view(&chosen, transaction);
        }
    }

    fn views_to_switch_between(&self) -> Vec<ViewedFolders> {
        let history = &self.folder_list.history;
        (history.views_most_recently_opened_first().into_iter())
            .filter(|viewed| self.folder_list.can_open(viewed))
            .filter(|viewed| !history.hides_from_the_switcher(viewed))
            .take(self.settings.general.folders_in_switcher.most_views())
            .collect()
    }

    fn first_selected_card(&self, views: &[ViewedFolders], step: SwitcherStep) -> usize {
        let starts_on_the_open_view = views
            .first()
            .is_some_and(|viewed| self.folder.views(viewed));
        match step {
            SwitcherStep::Forward if starts_on_the_open_view => 1,
            SwitcherStep::Forward => 0,
            SwitcherStep::Backward => views.len() - 1,
        }
    }

    fn cards_for_views(&self, views: Vec<ViewedFolders>) -> Vec<SwitcherCard> {
        let sorting = self.settings.general.sorting();
        (views.into_iter())
            .map(|viewed| {
                let rows = self.folder_list.rows_in(&viewed);
                card_of(viewed, &rows, sorting)
            })
            .collect()
    }

    fn leave_menus_and_text_fields(&mut self, transaction: &mut Tx) {
        self.menus.close_all();
        transaction.blur();
    }
}

impl Folder {
    pub(crate) fn is_the_open_view(&self, card: &SwitcherCard) -> bool {
        self.views(&card.folders)
    }

    fn views(&self, folders: &ViewedFolders) -> bool {
        self.viewed().as_ref() == Some(folders)
    }
}

fn capture_times_read_in_the_open_folder(
    open_folder: &Folder,
    photos: &Photos,
    covered: &Path,
) -> Option<KnownCaptureTimes> {
    if !open_folder.holds(covered) || !photos.has_read_every_photo() {
        return None;
    }
    let capture_times = (photos.records().iter())
        .filter(|record| {
            record
                .path
                .parent()
                .is_some_and(|folder| same_folder(folder, covered))
        })
        .filter_map(|record| Some((record.path.file_name()?.to_owned(), record.capture_time)))
        .collect();
    Some(Arc::new(capture_times))
}

fn selection_after_taking(selected: usize, taken: usize, cards_left: usize) -> usize {
    match selected.cmp(&taken) {
        Ordering::Less => selected,
        Ordering::Greater => selected - 1,
        Ordering::Equal => selected.min(cards_left.saturating_sub(1)),
    }
}

fn card_of(folders: ViewedFolders, rows: &[FolderRow], sorting: Sorting) -> SwitcherCard {
    let name = match (&folders, rows) {
        (ViewedFolders::All, _) => ALL_FOLDERS.to_owned(),
        (ViewedFolders::These(_), [only]) => only.name_with_parent(),
        (ViewedFolders::These(_), several) => names_of(several),
    };
    SwitcherCard {
        name,
        paths: (rows.iter().map(|row| display_path(&row.path)))
            .collect::<Vec<_>>()
            .join("\n"),
        photo_count: rows.iter().map(|row| row.photo_count).sum(),
        folders,
        tiles: None,
        cover: cover_request_of(rows, sorting),
    }
}

fn cover_request_of(rows: &[FolderRow], sorting: Sorting) -> Option<CoverRequest> {
    let first = rows.first()?;
    Some(CoverRequest {
        folder: first.path.clone(),
        photo_count: first.photo_count.unwrap_or_default(),
        sorting,
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;
    use crate::facts::tests::jpeg_taken_with;
    use crate::state::reading_without_blocking_tests::state_over;

    fn folder_of_one_photo() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let jpeg = jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:05", 1);
        std::fs::write(folder.path().join("a.jpg"), jpeg).unwrap();
        folder
    }

    #[test]
    fn the_open_folder_hands_over_the_capture_times_it_has_read() {
        let folder = folder_of_one_photo();
        let mut state = state_over(folder.path(), true);
        state.read_metadata_from_files();
        state.apply_metadata_events(&mut Tx::default());

        let open = state.folder.path.as_deref().unwrap();
        let known = capture_times_read_in_the_open_folder(&state.folder, &state.photos, open)
            .expect("the open folder was read");

        assert_eq!(known.len(), 1);
        assert!(known.get(OsStr::new("a.jpg")).is_some_and(Option::is_some));
    }

    #[test]
    fn another_folder_hands_over_nothing() {
        let folder = folder_of_one_photo();
        let other = folder_of_one_photo();
        let state = state_over(folder.path(), true);

        let known =
            capture_times_read_in_the_open_folder(&state.folder, &state.photos, other.path());

        assert!(known.is_none());
    }

    #[test]
    fn the_open_folder_hands_over_nothing_while_its_capture_times_are_still_being_read() {
        let folder = folder_of_one_photo();
        let mut state = state_over(folder.path(), true);
        state.photos.stage_photos_still_being_read();

        let open = state.folder.path.as_deref().unwrap();
        let known = capture_times_read_in_the_open_folder(&state.folder, &state.photos, open);

        assert!(known.is_none());
    }
}
