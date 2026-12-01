//! The left sidebar, straight on the base: navigation, cards, folders and cameras.

use cull_core::Action;
use rune::{El, Icon, Tx, col, el, icon, row, spacer, text};
use rune_kit::{IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::{chord_chip, thousands};
use crate::sample;
use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};

pub fn sidebar(s: &State) -> El {
    let toggle = IconButton::new(&icons::SIDEBAR)
        .variant(IconButtonVariant::Ghost)
        .label("Hide panels")
        .on_press_tx(|s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.apply(Action::TogglePanels, tx);
        })
        .build(kit());

    let mut bar = col()
        .key("sidebar")
        .w(size::SIDEBAR)
        .h_full()
        .px(space::L)
        .pt(space::S)
        .gap(space::XXS)
        .child(
            row()
                .w_full()
                .h(size::HEADER - space::XL)
                .center_y()
                .child(spacer())
                .child(toggle),
        )
        .child(nav(
            &icons::DOWNLOAD,
            "Ingest",
            chord_chip(s, Action::Ingest),
        ))
        .child(nav(
            &icons::MAGNIFYING_GLASS,
            "Search",
            chord_chip(s, Action::Search),
        ))
        .child(nav(
            &icons::ARROW_UP,
            "Uploads",
            s.sample.then(|| count(sample::UPLOADS)),
        ));

    if s.sample {
        bar = bar
            .child(section("Cards"))
            .children(sample::CARDS.iter().map(card));
    }

    bar = bar.child(section("Folders"));
    if s.sample {
        for (i, &(name, photos)) in sample::FOLDERS.iter().enumerate() {
            bar = bar.child(selectable(
                nav(&icons::FOLDER, name, Some(count(photos))),
                i == 0,
            ));
        }
        bar = bar.child(section("Cameras")).children(
            sample::CAMERAS
                .iter()
                .map(|&(name, photos)| nav(&icons::PHOTO, name, Some(count(photos)))),
        );
    } else {
        bar = bar.child(selectable(
            nav(&icons::FOLDER, &s.title, Some(count(s.len()))),
            true,
        ));
    }
    bar
}

/// An icon, a label and something at the far end.
fn nav(glyph: &'static Icon, label: &str, trailing: Option<El>) -> El {
    let c = colors();
    let mut item = row()
        .w_full()
        .h(size::NAV_ROW)
        .px(space::L)
        .gap(space::L)
        .radius(size::NAV_RADIUS)
        .center_y()
        .child(icon(glyph, size::ICON).color(c.muted))
        .child(
            text(label.to_owned())
                .grow(1.0)
                .truncate()
                .font(type_::BODY)
                .color(c.muted),
        );
    if let Some(trailing) = trailing {
        item = item.child(trailing);
    }
    item.hover_fill(c.raised).hit()
}

fn selectable(item: El, selected: bool) -> El {
    if selected {
        item.fill(colors().raised)
    } else {
        item
    }
}

fn count(n: usize) -> El {
    text(thousands(n)).font(type_::MONO).color(colors().dim)
}

fn section(title: &str) -> El {
    el().w_full()
        .px(space::L)
        .pt(space::XL)
        .pb(space::XS)
        .child(
            text(title.to_owned())
                .font(type_::SECONDARY)
                .color(colors().dim),
        )
}

/// A card being ingested: name and speed, a thin progress line, counts and time left.
fn card(card: &sample::Card) -> El {
    let c = colors();
    let mono = |value: String| text(value).font(type_::MONO).color(c.dim);
    let done = card.done as f32 / card.total.max(1) as f32;
    col()
        .w_full()
        .px(space::L)
        .py(space::S)
        .gap(space::S)
        .child(
            row()
                .w_full()
                .gap(space::M)
                .center_y()
                .child(icon(&icons::SERVER, size::ICON).color(c.muted))
                .child(text(card.name).font(type_::BODY).color(c.text))
                .child(spacer())
                .child(mono(card.speed.into())),
        )
        .child(
            row()
                .w_full()
                .h(size::PROGRESS)
                .radius(size::PROGRESS / 2.0)
                .fill(c.line_strong)
                .child(el().w_frac(done).h_full().fill(c.text)),
        )
        .child(
            row()
                .w_full()
                .gap(space::M)
                .center_y()
                .child(mono(format!("{} / {}", card.done, card.total)))
                .child(text(card.media).font(type_::SMALL).color(c.dim))
                .child(spacer())
                .child(mono(card.left.into())),
        )
}
