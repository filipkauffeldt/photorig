use rune::{El, ScrollSpec, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant};

use crate::state::{State, Updates};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

pub(super) fn release_notes_sheet(updates: &Updates) -> El {
    let (title, notes) = match updates.status.offer() {
        Some(offer) => (
            format!("What's new in PhotoRig {}", offer.version),
            offer.notes.clone(),
        ),
        None => (String::new(), String::new()),
    };
    col()
        .key("release-notes")
        .w(size::RELEASE_NOTES.0)
        .px(space::XXL)
        .py(space::XXL)
        .gap(space::XL)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(text(title).font(type_::TITLE).color(colors().text))
        .child(overlay_scrolled(
            col()
                .key("release-notes-scroll")
                .w_full()
                .max_h(size::RELEASE_NOTES.1)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    text(notes)
                        .key("release-notes-text")
                        .w_full()
                        .font(type_::BODY)
                        .color(colors().muted)
                        .wrap()
                        .selectable(true),
                ),
        ))
        .child(row().w_full().child(spacer()).child(close_button()))
}

fn close_button() -> El {
    Button::new("Close")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        })
        .build(kit())
        .key("close-release-notes")
}
