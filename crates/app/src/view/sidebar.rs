use cull_core::Action;
use rune::{El, Icon, Tx, col, el, icon, row, spacer, text};
use rune_kit::{IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::marks::{grouped_thousands, shortcut_chip};
use crate::sample;
use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn sidebar(state: &State) -> El {
    col()
        .key("sidebar")
        .w(size::SIDEBAR)
        .h_full()
        .px(space::L)
        .pt(space::S)
        .gap(space::XXS)
        .child(panel_toggle())
        .children(navigation(state))
        .children(card_section(state))
        .children(folder_section(state))
        .children(camera_section(state))
}

fn panel_toggle() -> El {
    let button = IconButton::new(&icons::SIDEBAR)
        .variant(IconButtonVariant::Ghost)
        .label("Hide panels")
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.apply(Action::TogglePanels, transaction);
        })
        .build(kit());
    row()
        .w_full()
        .h(size::HEADER - space::XL)
        .center_y()
        .child(spacer())
        .child(button)
}

fn navigation(state: &State) -> [El; 3] {
    [
        navigation_row(
            &icons::DOWNLOAD,
            "Ingest",
            shortcut_chip(state, Action::Ingest),
        ),
        navigation_row(
            &icons::MAGNIFYING_GLASS,
            "Search",
            shortcut_chip(state, Action::Search),
        ),
        navigation_row(
            &icons::ARROW_UP,
            "Uploads",
            state
                .shows_sample_content
                .then(|| photo_count(sample::UPLOADS)),
        ),
    ]
}

fn card_section(state: &State) -> Vec<El> {
    if !state.shows_sample_content {
        return Vec::new();
    }
    std::iter::once(section_title("Cards"))
        .chain(sample::CARDS.iter().map(ingest_card))
        .collect()
}

fn folder_section(state: &State) -> Vec<El> {
    let folders: Vec<(&str, usize)> = match state.shows_sample_content {
        true => sample::FOLDERS.to_vec(),
        false => vec![(state.folder.name.as_str(), state.image_count())],
    };
    let rows = folders
        .into_iter()
        .enumerate()
        .map(|(position, (name, count))| {
            let folder = navigation_row(&icons::FOLDER, name, Some(photo_count(count)));
            match position {
                0 => folder.fill(colors().raised),
                _ => folder,
            }
        });
    std::iter::once(section_title("Folders"))
        .chain(rows)
        .collect()
}

fn camera_section(state: &State) -> Vec<El> {
    if !state.shows_sample_content {
        return Vec::new();
    }
    let rows = sample::CAMERAS
        .iter()
        .map(|&(name, count)| navigation_row(&icons::PHOTO, name, Some(photo_count(count))));
    std::iter::once(section_title("Cameras"))
        .chain(rows)
        .collect()
}

fn navigation_row(glyph: &'static Icon, label: &str, trailing: Option<El>) -> El {
    row()
        .w_full()
        .h(size::NAV_ROW)
        .px(space::L)
        .gap(space::L)
        .radius(size::NAV_RADIUS)
        .center_y()
        .child(icon(glyph, size::ICON).color(colors().muted))
        .child(
            text(label.to_owned())
                .grow(1.0)
                .truncate()
                .font(type_::BODY)
                .color(colors().muted),
        )
        .children(trailing)
        .hover_fill(colors().raised)
        .hit()
}

fn photo_count(count: usize) -> El {
    text(grouped_thousands(count))
        .font(type_::MONO)
        .color(colors().dim)
}

fn section_title(title: &'static str) -> El {
    el().w_full()
        .px(space::L)
        .pt(space::XL)
        .pb(space::XS)
        .child(text(title).font(type_::SECONDARY).color(colors().dim))
}

fn ingest_card(card: &sample::Card) -> El {
    col()
        .w_full()
        .px(space::L)
        .py(space::S)
        .gap(space::S)
        .child(card_title(card))
        .child(progress_line(card.done as f32 / card.total.max(1) as f32))
        .child(card_status(card))
}

fn card_title(card: &sample::Card) -> El {
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(icon(&icons::SERVER, size::ICON).color(colors().muted))
        .child(text(card.name).font(type_::BODY).color(colors().text))
        .child(spacer())
        .child(dim_mono(card.speed.into()))
}

fn progress_line(fraction: f32) -> El {
    row()
        .w_full()
        .h(size::PROGRESS)
        .radius(size::PROGRESS / 2.0)
        .fill(colors().line_strong)
        .child(el().w_frac(fraction).h_full().fill(colors().text))
}

fn card_status(card: &sample::Card) -> El {
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(dim_mono(format!("{} / {}", card.done, card.total)))
        .child(text(card.media).font(type_::SMALL).color(colors().dim))
        .child(spacer())
        .child(dim_mono(card.time_left.into()))
}

fn dim_mono(content: String) -> El {
    text(content).font(type_::MONO).color(colors().dim)
}
