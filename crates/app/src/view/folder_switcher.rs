use rune::{Color, El, Pixels, SurfaceFit, Tx, col, el, icon, row, text};
use rune_theme_opencode::icons;

use super::glyphs;
use super::marks::{cover, grouped_thousands};
use super::name_cut::cut_name;
use crate::loader::CoverTiles;
use crate::settings::{NameKind, Settings};
use crate::state::{
    FOLDER_SWITCHER, State, SwitcherCard, WindowLayout, switcher_card_key,
    switcher_card_removal_key,
};
use crate::switcher_fit::{FitRules, Room, SwitcherFit, fit_switcher};
use crate::theme::{colors, size, space, type_};

const TILES_PER_ROW: usize = 2;

pub(super) fn switcher_panel(state: &State) -> El {
    let switcher_cards = state.folder_list.switcher_cards();
    let selected = state.folder_list.switcher_selected();
    let fit = fit_switcher(
        switcher_cards.len(),
        room_in_the_window(&state.window),
        FitRules::overview(),
    );
    let cards = switcher_cards
        .iter()
        .enumerate()
        .map(|(position, card)| folder_card(state, position, card, position == selected, &fit));
    switcher_frame(&fit, cards).key(FOLDER_SWITCHER)
}

fn room_in_the_window(window: &WindowLayout) -> Room {
    let [width, height] = window.window_size();
    Room {
        width: width - 2.0 * space::XL,
        height: height - 2.0 * space::XL,
    }
}

pub(in crate::view) fn switcher_frame(
    fit: &SwitcherFit,
    cards: impl IntoIterator<Item = El>,
) -> El {
    let mut waiting = cards.into_iter();
    let rows: Vec<El> = (0..fit.rows)
        .map(|_| {
            row()
                .gap(fit.gap())
                .justify_center()
                .children(waiting.by_ref().take(fit.per_row))
        })
        .collect();
    col()
        .items_center()
        .px(fit.frame_padding())
        .py(fit.frame_padding())
        .gap(fit.gap())
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .children(rows)
}

fn folder_card(
    state: &State,
    position: usize,
    card: &SwitcherCard,
    selected: bool,
    fit: &SwitcherFit,
) -> El {
    let (fill, ring) = match selected {
        true => (colors().raised, colors().text),
        false => (Color::TRANSPARENT, Color::TRANSPARENT),
    };
    let removal = (!state.folder.is_the_open_view(card)).then(|| removal_cross(position, selected));
    card_frame(fit, ring)
        .key(switcher_card_key(position))
        .fill(fill)
        .hover_fill(colors().raised)
        .hover_group()
        .child(mosaic(&card.tiles.clone().unwrap_or_default()).key(format!("mosaic{position}")))
        .children(fit.shows_names().then(|| card_name(&state.settings, card)))
        .children(
            fit.shows_counts()
                .then(|| card.photo_count.map(photo_count))
                .flatten(),
        )
        .children(removal)
        .role("button")
        .label(card.name.clone())
        .help(card.paths.clone())
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.switch_to_folder_card(position, transaction);
        })
}

pub(in crate::view) fn preview_card(
    settings: &Settings,
    position: usize,
    card: &SwitcherCard,
    fit: &SwitcherFit,
) -> El {
    card_frame(fit, Color::TRANSPARENT)
        .key(format!("preview-card{position}"))
        .child(mosaic(&card.tiles.clone().unwrap_or_default()))
        .children(fit.shows_names().then(|| card_name(settings, card)))
}

pub(in crate::view) fn placeholder_card(position: usize, fit: &SwitcherFit) -> El {
    let name = row().w_full().h(size::SWITCHER_NAME_LINE).center_y().child(
        el().w_full()
            .h(size::SWITCHER_NAME_LINE / 2.0)
            .fill(colors().hover)
            .radius(size::IMAGE_RADIUS),
    );
    card_frame(fit, Color::TRANSPARENT)
        .key(format!("preview-placeholder{position}"))
        .child(mosaic(&CoverTiles::default()))
        .children(fit.shows_names().then_some(name))
}

fn card_frame(fit: &SwitcherFit, ring: Color) -> El {
    col()
        .w(fit.card_width())
        .px(fit.card_padding())
        .py(fit.card_padding())
        .gap(fit.gap())
        .border(size::SWITCHER_RING, ring)
        .radius(size::NAV_RADIUS)
}

fn photo_count(count: usize) -> El {
    text(grouped_thousands(count))
        .font(type_::MONO)
        .color(colors().dim)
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
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.remove_switcher_card(position);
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

fn card_name(settings: &Settings, card: &SwitcherCard) -> El {
    let set_icon = (card.folders.single().is_none())
        .then(|| icon(&glyphs::STACKED_FOLDERS, size::SWITCHER_SET_ICON).color(colors().muted));
    let name = cut_name(text(card.name.clone()), NameKind::Folder, settings)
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
