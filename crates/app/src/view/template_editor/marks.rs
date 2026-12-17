use photorig_meta::TemplateLabel;
use rune::{El, Tx, el, row, text};
use rune_kit::{Checkbox, SegmentedControl};

use super::super::marks::{LABELS, mark_button};
use super::editor_row;
use crate::state::State;
use crate::template_draft::TemplateDraft;
use crate::theme::{self, colors, kit, size, space, type_};

pub(super) fn mark_rows(draft: &TemplateDraft) -> [El; 3] {
    [
        mark_row(
            "rating",
            "Rating",
            draft.rating.is_some(),
            State::toggle_template_rating,
            rating_choice(draft.rating),
        ),
        mark_row(
            "label",
            "Label",
            draft.label.is_some(),
            State::toggle_template_label,
            label_choice(draft.label),
        ),
        mark_row(
            "tagged",
            "Tagged",
            draft.tagged.is_some(),
            State::toggle_template_tag,
            tag_choice(draft.tagged),
        ),
    ]
}

fn mark_row(
    slug: &'static str,
    label: &'static str,
    included: bool,
    toggle: fn(&mut State),
    choice: El,
) -> El {
    let checkbox = Checkbox::new(included)
        .label(format!("Include {label}"))
        .hide_label()
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            toggle(state);
        })
        .build(kit())
        .pr(size::CHECKBOX_TRAILING_GAP)
        .key(format!("include-{slug}"));
    let value = row()
        .key(format!("value-{slug}"))
        .grow(1.0)
        .min_w(0.0)
        .h(size::FIELD)
        .center_y()
        .child(choice);
    editor_row(checkbox, label, !included, value, None)
}

fn rating_choice(rating: Option<u8>) -> El {
    let stars = (1..=5u8).map(|stars| {
        let (glyph, ink) = match rating.is_some_and(|rating| stars <= rating) {
            true => ("★", colors().text),
            false => ("☆", colors().dim),
        };
        choice_button(
            format!("template-rating-{stars}"),
            format!("{stars} stars"),
            move |state| state.set_template_rating(stars),
        )
        .child(text(glyph).font(type_::TITLE).color(ink))
    });
    let none = none_button("template-rating-0", rating == Some(0), |state| {
        state.set_template_rating(0)
    });
    choices().children(stars).child(none)
}

fn label_choice(chosen: Option<TemplateLabel>) -> El {
    let dots = LABELS.into_iter().map(|label| {
        let dot = el()
            .size(size::MENU_DOT, size::MENU_DOT)
            .radius(size::MENU_DOT / 2.0)
            .fill(theme::label_color(label));
        let button = choice_button(
            format!("template-label-{label:?}"),
            format!("{label:?} label"),
            move |state| state.choose_template_label(label),
        )
        .child(dot);
        match chosen == Some(TemplateLabel::Color(label)) {
            true => button.outline(size::HAIRLINE, 0.0, colors().text),
            false => button,
        }
    });
    let none = none_button(
        "template-label-none",
        chosen == Some(TemplateLabel::Cleared),
        |state| state.clear_template_label(),
    );
    choices().children(dots).child(none)
}

fn tag_choice(tagged: Option<bool>) -> El {
    let Some(tagged) = tagged else {
        return text("–").font(type_::SECONDARY).color(colors().dim);
    };
    let picked = match tagged {
        true => 0,
        false => 1,
    };
    SegmentedControl::new(&["Tagged", "Untagged"], Some(picked))
        .label("Tagged")
        .fit()
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            state.set_template_tag(picked == 0);
        })
        .build(theme::segmented_kit())
        .key("template-tagged")
}

fn choices() -> El {
    row().gap(space::S).center_y()
}

fn choice_button(key: String, label: String, choose: impl Fn(&mut State) + 'static) -> El {
    mark_button(key, label, move |state, _| choose(state)).min_w(size::MENU_SWATCH)
}

fn none_button(key: &'static str, chosen: bool, choose: fn(&mut State)) -> El {
    let ink = match chosen {
        true => colors().text,
        false => colors().dim,
    };
    let button = choice_button(key.to_owned(), "none".to_owned(), choose)
        .px(space::S)
        .child(text("none").font(type_::SECONDARY).color(ink));
    match chosen {
        true => button.fill(colors().raised),
        false => button,
    }
}
