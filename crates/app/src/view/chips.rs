use rune::{El, Span, Tx, row, text};

use crate::state::State;
use crate::theme::{colors, size, space, type_};

pub(super) fn chip_row() -> El {
    row().w_full().flex_wrap().gap(space::S).center_y()
}

pub(super) fn chip(value: &str, spans: Vec<Span>) -> El {
    row()
        .h(size::CHIP)
        .px(space::M)
        .gap(space::S)
        .radius(size::CHIP_RADIUS)
        .fill(colors().hover)
        .center_y()
        .child(
            text(value.to_owned())
                .font(type_::SECONDARY)
                .color(colors().text)
                .spans(spans),
        )
}

pub(super) fn removable_chip(
    key: String,
    value: &str,
    spans: Vec<Span>,
    remove: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let cross = row()
        .key(key)
        .role("button")
        .label(format!("Remove {value}"))
        .center_y()
        .child(text("✕").font(type_::STARS).color(colors().dim))
        .preserve_focus_on_press(true)
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            remove(state, transaction);
        });
    chip(value, spans).child(cross)
}
