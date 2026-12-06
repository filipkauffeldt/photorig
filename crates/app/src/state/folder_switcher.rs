use rune::Tx;

use super::{FolderRow, Overlay, State};
use crate::folder_identity::same_folder;
use crate::loader::{CoverRequest, CoverTiles};

const FEWEST_FOLDERS_TO_SWITCH_BETWEEN: usize = 2;
const MOST_FOLDERS_TO_SWITCH_BETWEEN: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitcherStep {
    Forward,
    Backward,
}

pub(crate) struct SwitcherCard {
    pub(crate) folder: FolderRow,
    pub(crate) tiles: CoverTiles,
}

#[derive(Default)]
pub(crate) struct FolderSwitcher {
    pub(crate) cards: Vec<SwitcherCard>,
    pub(crate) selected: usize,
}

impl FolderSwitcher {
    pub(crate) fn step(&mut self, step: SwitcherStep) {
        let count = self.cards.len();
        let places_ahead = match step {
            SwitcherStep::Forward => 1,
            SwitcherStep::Backward => count - 1,
        };
        self.selected = (self.selected + places_ahead) % count;
    }
}

impl State {
    pub(crate) fn open_folder_switcher(&mut self, step: SwitcherStep, transaction: &mut Tx) {
        self.refresh_recent_folders();
        let folders = self.recent_folders_most_recently_opened_first();
        if folders.len() < FEWEST_FOLDERS_TO_SWITCH_BETWEEN {
            return;
        }
        let selected = self.first_selected_card(&folders, step);
        let cards = self.switcher_cards(folders);
        self.leave_menus_and_text_fields(transaction);
        self.folder_switcher = FolderSwitcher { cards, selected };
        self.overlay = Overlay::FolderSwitcher;
    }

    pub(crate) fn switch_to_selected_folder(&mut self, transaction: &mut Tx) {
        self.switch_to_folder_card(self.folder_switcher.selected, transaction);
    }

    pub(crate) fn switch_to_folder_card(&mut self, position: usize, transaction: &mut Tx) {
        let Some(card) = self.folder_switcher.cards.get(position) else {
            return;
        };
        let chosen = card.folder.path.clone();
        self.close_overlay();
        if !self.is_open_folder(&chosen) {
            self.open_folder(&chosen, transaction);
        }
    }

    fn recent_folders_most_recently_opened_first(&self) -> Vec<FolderRow> {
        self.settings
            .folders_most_recently_opened_first()
            .iter()
            .filter_map(|path| {
                (self.recent_folders.iter()).find(|row| same_folder(&row.path, path))
            })
            .take(MOST_FOLDERS_TO_SWITCH_BETWEEN)
            .cloned()
            .collect()
    }

    fn first_selected_card(&self, folders: &[FolderRow], step: SwitcherStep) -> usize {
        let starts_on_the_open_folder = folders
            .first()
            .is_some_and(|folder| self.is_open_folder(&folder.path));
        match step {
            SwitcherStep::Forward if starts_on_the_open_folder => 1,
            SwitcherStep::Forward => 0,
            SwitcherStep::Backward => folders.len() - 1,
        }
    }

    fn switcher_cards(&mut self, folders: Vec<FolderRow>) -> Vec<SwitcherCard> {
        let sort = self.settings.general.sort;
        let requests: Vec<CoverRequest> = folders
            .iter()
            .map(|folder| CoverRequest {
                folder: folder.path.clone(),
                photo_count: folder.photo_count,
                sort,
            })
            .collect();
        let tiles = self
            .folder_covers
            .tiles_for(&requests, self.loader.decodes_inline());
        folders
            .into_iter()
            .zip(tiles)
            .map(|(folder, tiles)| SwitcherCard { folder, tiles })
            .collect()
    }

    fn leave_menus_and_text_fields(&mut self, transaction: &mut Tx) {
        self.close_photo_menu();
        self.close_folder_menu();
        self.close_sort_menu();
        transaction.blur();
    }
}
