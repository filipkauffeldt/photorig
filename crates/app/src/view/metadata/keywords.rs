use rune::{El, Tx, col, row, text};

use super::Panel;
use super::fields::{input_box, single_line_input};
use crate::metadata::{Field, Shared, shared_keywords};
use crate::state::State;
use crate::theme::{colors, size, space, type_};

pub(super) fn keyword_editor(panel: &Panel) -> El {
    let keywords = panel
        .photos
        .first()
        .map_or(&[][..], |(_, fields)| &fields.keywords);
    let chips = keywords
        .iter()
        .enumerate()
        .map(|(position, keyword)| removable_chip(position, keyword));
    let input = col()
        .key("keyword-input")
        .grow(1.0)
        .min_w(size::KEYWORD_INPUT)
        .child(
            input_box(panel.state, Field::Keywords)
                .child(single_line_input(panel.state, Field::Keywords)),
        );
    chip_row().children(chips).child(input)
}

pub(super) fn shared_keyword_chips(panel: &Panel) -> El {
    let lists = panel.photos.iter().map(|(_, fields)| &fields.keywords[..]);
    let row = chip_row().key("field-keywords").min_h(size::CHIP);
    match shared_keywords(lists) {
        Shared::Same(keywords) => row.children(keywords.iter().map(|keyword| chip(keyword))),
        Shared::Differs => row.child(text("Differs").font(type_::SECONDARY).color(colors().dim)),
    }
}

fn chip_row() -> El {
    row().w_full().flex_wrap().gap(space::S).center_y()
}

fn chip(keyword: &str) -> El {
    row()
        .h(size::CHIP)
        .px(space::M)
        .gap(space::S)
        .radius(size::CHIP_RADIUS)
        .fill(colors().hover)
        .center_y()
        .child(
            text(keyword.to_owned())
                .font(type_::SECONDARY)
                .color(colors().text),
        )
}

fn removable_chip(position: usize, keyword: &str) -> El {
    let remove = row()
        .key(format!("remove-keyword-{position}"))
        .role("button")
        .label(format!("Remove {keyword}"))
        .center_y()
        .child(text("✕").font(type_::STARS).color(colors().dim))
        .preserve_focus_on_press(true)
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.remove_keyword(position);
        });
    chip(keyword).child(remove)
}
