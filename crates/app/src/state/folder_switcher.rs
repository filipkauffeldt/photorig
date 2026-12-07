use cull_core::path::display_path;
use rune::Tx;

use super::folder::{ALL_FOLDERS, names_of};
use super::{FolderRow, Overlay, State};
use crate::folder_identity::ViewedFolders;
use crate::loader::{CoverRequest, CoverTiles};

const FEWEST_FOLDERS_TO_SWITCH_BETWEEN: usize = 2;
const MOST_FOLDERS_TO_SWITCH_BETWEEN: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitcherStep {
    Forward,
    Backward,
}

pub(crate) struct SwitcherCard {
    pub(crate) folders: ViewedFolders,
    pub(crate) name: String,
    pub(crate) is_nested: bool,
    pub(crate) paths: String,
    pub(crate) photo_count: usize,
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
        let views = self.views_to_switch_between();
        if views.len() < FEWEST_FOLDERS_TO_SWITCH_BETWEEN {
            return;
        }
        let selected = self.first_selected_card(&views, step);
        let cards = self.switcher_cards(views);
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
            .filter(|viewed| self.lists_every_folder_of(viewed))
            .take(MOST_FOLDERS_TO_SWITCH_BETWEEN)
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

    fn switcher_cards(&mut self, views: Vec<ViewedFolders>) -> Vec<SwitcherCard> {
        let sort = self.settings.general.sort;
        let rows: Vec<Vec<FolderRow>> = views.iter().map(|viewed| self.rows_in(viewed)).collect();
        let requests: Vec<CoverRequest> = (rows.iter())
            .filter_map(|rows| {
                Some(CoverRequest {
                    folder: rows.first()?.path.clone(),
                    photo_count: rows.first()?.photo_count,
                    sort,
                })
            })
            .collect();
        let tiles = self
            .folder_covers
            .tiles_for(&requests, self.loader.decodes_inline());
        (views.into_iter().zip(rows).zip(tiles))
            .map(|((folders, rows), tiles)| card_of(folders, &rows, tiles))
            .collect()
    }

    fn leave_menus_and_text_fields(&mut self, transaction: &mut Tx) {
        self.close_photo_menu();
        self.close_folder_menu();
        self.close_sort_menu();
        transaction.blur();
    }
}

fn card_of(folders: ViewedFolders, rows: &[FolderRow], tiles: CoverTiles) -> SwitcherCard {
    let name = match (&folders, rows) {
        (ViewedFolders::All, _) => ALL_FOLDERS.to_owned(),
        (ViewedFolders::These(_), [only]) => only.name_with_parent(),
        (ViewedFolders::These(_), several) => names_of(several),
    };
    SwitcherCard {
        is_nested: matches!(rows, [only] if only.nesting.is_some()),
        name,
        paths: (rows.iter().map(|row| display_path(&row.path)))
            .collect::<Vec<_>>()
            .join("\n"),
        photo_count: rows.iter().map(|row| row.photo_count).sum(),
        folders,
        tiles,
    }
}
