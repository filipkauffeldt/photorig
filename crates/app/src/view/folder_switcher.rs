use rune::{Color, El, Pixels, SurfaceFit, Tx, col, el, icon, row, text};
use rune_theme_opencode::icons;

use super::glyphs;
use super::marks::{cover, grouped_thousands};
use super::name_cut::cut_name;
use crate::loader::CoverTiles;
use crate::settings::NameKind;
use crate::state::{
    FOLDER_SWITCHER, State, SwitcherCard, switcher_card_key, switcher_card_removal_key,
};
use crate::theme::{colors, size, space, type_};

const TILES_PER_ROW: usize = 2;

pub(super) fn switcher_panel(state: &State) -> El {
    let switcher = &state.folder_switcher;
    let cards =
        switcher.cards.iter().enumerate().map(|(position, card)| {
            folder_card(state, position, card, position == switcher.selected)
        });
    row()
        .key(FOLDER_SWITCHER)
        .scroll_x()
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

fn folder_card(state: &State, position: usize, card: &SwitcherCard, selected: bool) -> El {
    let (fill, ring) = match selected {
        true => (colors().raised, colors().text),
        false => (Color::TRANSPARENT, Color::TRANSPARENT),
    };
    let removal = (!state.is_the_open_view(card)).then(|| removal_cross(position, selected));
    col()
        .key(switcher_card_key(position))
        .w(size::SWITCHER_CARD)
        .shrink()
        .min_w(0.0)
        .px(space::M)
        .py(space::M)
        .gap(space::XS)
        .fill(fill)
        .hover_fill(colors().raised)
        .border(size::SWITCHER_RING, ring)
        .radius(size::NAV_RADIUS)
        .hover_group()
        .child(mosaic(&card.tiles.clone().unwrap_or_default()).key(format!("mosaic{position}")))
        .child(card_name(state, card).mt(space::XS))
        .children(card.photo_count.map(|count| {
            text(grouped_thousands(count))
                .font(type_::MONO)
                .color(colors().dim)
        }))
        .children(removal)
        .role("button")
        .label(card.name.clone())
        .help(card.paths.clone())
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.switch_to_folder_card(position, transaction);
        })
}

fn removal_cross(position: usize, always_shown: bool) -> El {
    let cross = el()
        .key(switcher_card_removal_key(position))
        .w(size::SWITCHER_REMOVE)
        .h(size::SWITCHER_REMOVE)
        .center()
        .fill(colors().hover)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SWITCHER_REMOVE / 2.0)
        .hover_fill(colors().text)
        .hover_border(colors().text)
        .hover_group()
        .child(
            icon(&icons::CLOSE_SMALL, size::ICON)
                .color(colors().text)
                .group_color(colors().base),
        )
        .role("button")
        .label("Remove from overview")
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.remove_switcher_card(position, transaction);
        });
    let corner = el()
        .pin(
            None,
            Some(size::SWITCHER_REMOVE_INSET),
            Some(size::SWITCHER_REMOVE_INSET),
            None,
        )
        .child(cross);
    match always_shown {
        true => corner,
        false => corner.group_opacity(0.0, 1.0),
    }
}

fn card_name(state: &State, card: &SwitcherCard) -> El {
    let set_icon = (card.folders.single().is_none())
        .then(|| icon(&glyphs::STACKED_FOLDERS, size::SWITCHER_SET_ICON).color(colors().muted));
    let name = cut_name(text(card.name.clone()), NameKind::Folder, state)
        .grow(1.0)
        .min_w(0.0)
        .font(type_::BODY)
        .color(colors().text);
    row()
        .w_full()
        .min_w(0.0)
        .gap(space::S)
        .center_y()
        .children(set_icon)
        .child(name)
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
