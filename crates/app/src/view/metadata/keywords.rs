use rune::{Color, El, Tx, col, row, text};
use rune_kit::{Placement, popover};

use super::Panel;
use super::fields::{input_box, single_line_input};
use crate::metadata::{Field, Shared, shared_keywords};
use crate::panels::PanelEdge;
use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};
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
    chip_row()
        .key("keyword-editor")
        .children(chips)
        .child(input)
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

pub(in crate::view) fn keyword_suggestions(state: &State) -> Option<El> {
    let suggestions = state.keyword_suggestions()?;
    if suggestions.shown().is_empty() {
        return None;
    }
    let chosen = suggestions.chosen();
    let rows = suggestions
        .shown()
        .iter()
        .enumerate()
        .map(|(position, keyword)| {
            suggestion_row(position, keyword.clone(), chosen == Some(position))
        });
    let surface = col()
        .key("keyword-suggestions")
        .w(state.window.panels.length_of(PanelEdge::Metadata) - 2.0 * space::XL)
        .px(space::XS)
        .py(space::XS)
        .preserve_focus_on_press(true)
        .hit()
        .children(rows);
    let surface = popover::raised(kit(), surface, size::FIELD_RADIUS);
    Some(popover::anchored(
        kit(),
        surface,
        "keyword-editor",
        Placement::BottomStart,
        space::XS,
    ))
}

fn suggestion_row(position: usize, keyword: String, selected: bool) -> El {
    let chosen = keyword.clone();
    let fill = match selected {
        true => colors().hover,
        false => Color::TRANSPARENT,
    };
    row()
        .key(format!("keyword-suggestion-{position}"))
        .role("option")
        .label(keyword.clone())
        .w_full()
        .h(size::KEYWORD_SUGGESTION_ROW)
        .center_y()
        .px(space::M - space::XS)
        .radius(size::CHIP_RADIUS)
        .fill(fill)
        .hover_fill(colors().hover)
        .preserve_focus_on_press(true)
        .hit()
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.add_chosen_keyword(chosen.clone());
        })
        .child(
            text(keyword)
                .font(type_::SECONDARY)
                .color(colors().text)
                .truncate(),
        )
}
