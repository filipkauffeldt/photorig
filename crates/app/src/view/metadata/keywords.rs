use rune::{El, col, text};

use super::Panel;
use super::fields::{input_box, single_line_input};
use crate::metadata::{Field, Shared, shared_keywords};
use crate::theme::{colors, size, type_};
use crate::view::chips::{chip, chip_row, removable_chip};

pub(super) fn keyword_editor(panel: &Panel) -> El {
    let keywords = panel
        .photos
        .first()
        .map_or(&[][..], |(_, fields)| &fields.keywords);
    let chips = keywords.iter().enumerate().map(|(position, keyword)| {
        removable_chip(
            format!("remove-keyword-{position}"),
            keyword,
            Vec::new(),
            move |state, _| state.remove_keyword(position),
        )
    });
    let input = col()
        .key("keyword-input")
        .grow(1.0)
        .min_w(size::KEYWORD_INPUT)
        .child(
            input_box(panel.inspector, Field::Keywords)
                .child(single_line_input(panel.inspector, Field::Keywords)),
        );
    chip_row().children(chips).child(input)
}

pub(super) fn shared_keyword_chips(panel: &Panel) -> El {
    let lists = panel.photos.iter().map(|(_, fields)| &fields.keywords[..]);
    let row = chip_row().key("field-keywords").min_h(size::CHIP);
    match shared_keywords(lists) {
        Shared::Same(keywords) => {
            row.children(keywords.iter().map(|keyword| chip(keyword, Vec::new())))
        }
        Shared::Differs => row.child(text("Differs").font(type_::SECONDARY).color(colors().dim)),
    }
}
