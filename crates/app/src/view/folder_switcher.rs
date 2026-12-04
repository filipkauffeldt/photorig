use cull_core::path::display_path;
use rune::{Color, El, Pixels, SurfaceFit, Tx, col, el, row, text};

use super::marks::{cover, grouped_thousands};
use crate::loader::CoverTiles;
use crate::state::{FolderRow, State, SwitcherCard};
use crate::theme::{colors, size, space, type_};

const TILES_PER_ROW: usize = 2;

pub(super) fn switcher_panel(state: &State) -> El {
    let switcher = &state.folder_switcher;
    let cards = switcher
        .cards
        .iter()
        .enumerate()
        .map(|(position, card)| folder_card(position, card, position == switcher.selected));
    row()
        .key("folder-switcher")
        .shrink()
        .min_w(0.0)
        .mx(space::XL)
        .px(space::L)
        .py(space::L)
        .gap(space::XS)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .children(cards)
}

fn folder_card(position: usize, card: &SwitcherCard, selected: bool) -> El {
    let (fill, ring) = match selected {
        true => (colors().raised, colors().text),
        false => (Color::TRANSPARENT, Color::TRANSPARENT),
    };
    col()
        .key(format!("switch-folder{position}"))
        .w(size::SWITCHER_CARD)
        .shrink()
        .min_w(0.0)
        .px(space::M)
        .py(space::M)
        .gap(space::XS)
        .fill(fill)
        .border(size::SWITCHER_RING, ring)
        .radius(size::NAV_RADIUS)
        .child(mosaic(&card.tiles).key(format!("mosaic{position}")))
        .child(
            card_name(&card.folder)
                .mt(space::XS)
                .w_full()
                .min_w(0.0)
                .font(type_::BODY)
                .color(colors().text),
        )
        .child(
            text(grouped_thousands(card.folder.photo_count))
                .font(type_::MONO)
                .color(colors().dim),
        )
        .role("button")
        .label(card.folder.name_with_parent())
        .help(display_path(&card.folder.path))
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.switch_to_folder_card(position, transaction);
        })
}

fn card_name(folder: &FolderRow) -> El {
    let name = text(folder.name_with_parent());
    match folder.nesting {
        Some(_) => name.truncate_middle(),
        None => name.truncate(),
    }
}

fn mosaic(tiles: &CoverTiles) -> El {
    let rows = tiles.chunks(TILES_PER_ROW).map(|pair| {
        row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(space::XXS)
            .children(pair.iter().map(tile))
    });
    el().w_full()
        .aspect_ratio(size::SWITCHER_MOSAIC_ASPECT)
        .child(cover().child(col().w_full().h_full().gap(space::XXS).children(rows)))
}

fn tile(pixels: &Pixels) -> El {
    el().grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(colors().hover)
        .radius(size::IMAGE_RADIUS)
        .child(
            cover()
                .radius(size::IMAGE_RADIUS)
                .pixels_fit(pixels, SurfaceFit::Fill),
        )
}
