use std::cmp::Ordering;

use photorig_core::path::display_path;
use rune::Tx;

use super::folder::{ALL_FOLDERS, names_of};
use super::{FolderRow, Overlay, State};
use crate::folder_identity::ViewedFolders;
use crate::loader::{CoverRequest, CoverTiles};
use crate::settings::SortOrder;

const FEWEST_FOLDERS_TO_SWITCH_BETWEEN: usize = 2;
const CARDS_COVERED_ON_EACH_SIDE_OF_THE_SELECTION: usize = 8;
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

    fn take_card(&mut self, position: usize) -> SwitcherCard {
        let taken = self.cards.remove(position);
        self.selected = selection_after_taking(self.selected, position, self.cards.len());
        taken
    }

    fn is_near_the_selection(&self, position: usize) -> bool {
        self.selected.abs_diff(position) <= CARDS_COVERED_ON_EACH_SIDE_OF_THE_SELECTION
    }
}

impl State {
    pub(crate) fn open_folder_switcher(&mut self, step: SwitcherStep, transaction: &mut Tx) {
        self.refresh_recent_folders();
        let views = self.views_to_switch_between();
        if views.len() < FEWEST_FOLDERS_TO_SWITCH_BETWEEN {
            return;
        }
        let selected = self.first_selected_card(&views, step);
        let cards = self.switcher_cards(views);
        self.leave_menus_and_text_fields(transaction);
        self.folder_switcher = FolderSwitcher { cards, selected };
        self.overlay = Overlay::FolderSwitcher;
        self.show_the_selected_card(transaction);
    }

    pub(crate) fn step_through_the_folder_switcher(
        &mut self,
        step: SwitcherStep,
        transaction: &mut Tx,
    ) {
        self.folder_switcher.step(step);
        self.show_the_selected_card(transaction);
    }

    fn show_the_selected_card(&mut self, transaction: &mut Tx) {
        self.cover_the_cards_near_the_selection();
        let selected = switcher_card_key(self.folder_switcher.selected);
        transaction.scroll_into_view_in(FOLDER_SWITCHER, selected);
    }

    fn cover_the_cards_near_the_selection(&mut self) {
        let switcher = &mut self.folder_switcher;
        let (positions, requests): (Vec<usize>, Vec<CoverRequest>) = (switcher.cards.iter())
            .enumerate()
            .filter(|(position, card)| {
                card.tiles.is_some() || switcher.is_near_the_selection(*position)
            })
            .filter_map(|(position, card)| Some((position, card.cover.clone()?)))
            .unzip();
        let tiles = self
            .folder_covers
            .tiles_for(&requests, self.loader.decodes_inline());
        for (position, tiles) in positions.into_iter().zip(tiles) {
            switcher.cards[position].tiles = Some(tiles);
        }
    }

    pub(crate) fn remove_selected_switcher_card(&mut self, transaction: &mut Tx) {
        self.remove_switcher_card(self.folder_switcher.selected, transaction);
    }

    pub(crate) fn remove_switcher_card(&mut self, position: usize, transaction: &mut Tx) {
        let removable = (self.folder_switcher.cards.get(position))
            .is_some_and(|card| !self.is_the_open_view(card));
        if !removable {
            return;
        }
        let removed = self.folder_switcher.take_card(position);
        self.settings.remove_from_the_switcher(&removed.folders);
        self.save_settings();
        match self.folder_switcher.cards.is_empty() {
            true => self.close_overlay(),
            false => self.show_the_selected_card(transaction),
        }
    }

    pub(crate) fn close_the_selected_switcher_view(&mut self, transaction: &mut Tx) {
        let switcher = &self.folder_switcher;
        let Some(card) = switcher.cards.get(switcher.selected) else {
            return;
        };
        match &card.folders {
            ViewedFolders::All => self.ask_to_close_all(),
            ViewedFolders::These(set) => {
                let closed = set.folders().to_vec();
                self.close_folders(&closed, transaction);
                self.drop_the_cards_that_can_no_longer_open(transaction);
            }
        }
    }

    fn drop_the_cards_that_can_no_longer_open(&mut self, transaction: &mut Tx) {
        let still_open = self.views_to_switch_between();
        let shown: Vec<ViewedFolders> = (self.folder_switcher.cards.iter())
            .map(|card| card.folders.clone())
            .collect();
        let kept: Vec<ViewedFolders> = (shown.iter())
            .filter(|viewed| still_open.contains(viewed))
            .cloned()
            .collect();
        if kept.is_empty() {
            self.close_overlay();
            return;
        }
        let selected = selection_after_closing(&shown, self.folder_switcher.selected, &kept);
        let cards = self.switcher_cards(kept);
        self.folder_switcher = FolderSwitcher { cards, selected };
        self.show_the_selected_card(transaction);
    }

    pub(crate) fn is_the_open_view(&self, card: &SwitcherCard) -> bool {
        self.views(&card.folders)
    }

    pub(crate) fn switch_to_selected_folder(&mut self, transaction: &mut Tx) {
        self.switch_to_folder_card(self.folder_switcher.selected, transaction);
    }

    pub(crate) fn switch_to_folder_card(&mut self, position: usize, transaction: &mut Tx) {
        let Some(card) = self.folder_switcher.cards.get(position) else {
            return;
        };
        let chosen = card.folders.clone();
        self.close_overlay();
        if !self.views(&chosen) {
            self.open_view(&chosen, transaction);
        }
    }

    fn views(&self, folders: &ViewedFolders) -> bool {
        self.folder.viewed().as_ref() == Some(folders)
    }

    fn views_to_switch_between(&self) -> Vec<ViewedFolders> {
        (self.settings.views_most_recently_opened_first().into_iter())
            .filter(|viewed| self.can_open(viewed))
            .filter(|viewed| !self.settings.hides_from_the_switcher(viewed))
            .collect()
    }

    fn first_selected_card(&self, views: &[ViewedFolders], step: SwitcherStep) -> usize {
        let starts_on_the_open_view = views.first().is_some_and(|viewed| self.views(viewed));
        match step {
            SwitcherStep::Forward if starts_on_the_open_view => 1,
            SwitcherStep::Forward => 0,
            SwitcherStep::Backward => views.len() - 1,
        }
    }

    fn switcher_cards(&self, views: Vec<ViewedFolders>) -> Vec<SwitcherCard> {
        let sort = self.settings.general.sort;
        (views.into_iter())
            .map(|viewed| {
                let rows = self.rows_in(&viewed);
                card_of(viewed, &rows, sort)
            })
            .collect()
    }

    fn leave_menus_and_text_fields(&mut self, transaction: &mut Tx) {
        self.close_photo_menu();
        self.close_folder_menu();
        self.close_sort_menu();
        transaction.blur();
    }
}

fn selection_after_taking(selected: usize, taken: usize, cards_left: usize) -> usize {
    match selected.cmp(&taken) {
        Ordering::Less => selected,
        Ordering::Greater => selected - 1,
        Ordering::Equal => selected.min(cards_left.saturating_sub(1)),
    }
}

fn selection_after_closing(
    shown: &[ViewedFolders],
    closed: usize,
    kept: &[ViewedFolders],
) -> usize {
    let after_the_closed_card = shown.get(closed + 1..).unwrap_or_default();
    (kept.iter())
        .position(|viewed| after_the_closed_card.contains(viewed))
        .unwrap_or(kept.len().saturating_sub(1))
}

fn card_of(folders: ViewedFolders, rows: &[FolderRow], sort: SortOrder) -> SwitcherCard {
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
        cover: cover_request_of(rows, sort),
    }
}

fn cover_request_of(rows: &[FolderRow], sort: SortOrder) -> Option<CoverRequest> {
    let first = rows.first()?;
    Some(CoverRequest {
        folder: first.path.clone(),
        photo_count: first.photo_count.unwrap_or_default(),
        sort,
    })
}
