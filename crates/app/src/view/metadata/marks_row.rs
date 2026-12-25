use photorig_core::{Action, ColorLabel, ImageRecord, Rating};
use rune::{El, el, row, text};

use super::super::marks::{LABELS, MOST_STARS, mark_button, rejected_mark, tag_flag};
use crate::action_names::action_name;
use crate::metadata::Shared;
use crate::state::{AutoAdvance, State};
use crate::theme::{self, colors, size, space, type_};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Marks {
    rating: Rating,
    label: Option<ColorLabel>,
    tagged: bool,
}

impl Marks {
    pub(super) fn of(record: &ImageRecord) -> Self {
        Self {
            rating: record.rating,
            label: record.label,
            tagged: record.tagged,
        }
    }
}

pub(super) fn marks_row(marks: Shared<Option<Marks>>, hovered_star: Option<u8>) -> El {
    let (shown, mixed) = match marks {
        Shared::Same(marks) => (marks.unwrap_or_default(), false),
        Shared::Differs => (Marks::default(), true),
    };
    row()
        .key("marks-row")
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S)
        .center_y()
        .child(rating_buttons(shown.rating, hovered_star, mixed))
        .child(label_buttons(shown.label, mixed))
        .child(tag_button(shown.tagged, mixed))
        .children(mixed.then(mixed_note))
}

pub(super) fn marks_width() -> f32 {
    let stars = f32::from(MOST_STARS) * size::STAR_BUTTON;
    let labels = LABELS.len() as f32 * size::LABEL_BUTTON;
    stars + space::S + labels + space::S + size::TAG_BUTTON
}

fn rating_buttons(rating: Rating, hovered_star: Option<u8>, mixed: bool) -> El {
    match rating.is_rejected() {
        true => rejected_in_the_place_of_the_stars(),
        false => star_buttons(rating, hovered_star, mixed),
    }
}

fn rejected_in_the_place_of_the_stars() -> El {
    let button = compact_button(
        "mark-rejected".to_owned(),
        action_name(Action::ToggleReject),
        size::STAR_BUTTON,
        Action::ToggleReject,
    )
    .child(rejected_mark(size::INSPECTOR_REJECTED_MARK, colors().text));
    row()
        .w(f32::from(MOST_STARS) * size::STAR_BUTTON)
        .shrink()
        .child(button)
}

fn star_buttons(rating: Rating, hovered_star: Option<u8>, mixed: bool) -> El {
    let stars = (1..=MOST_STARS).map(|stars| star_button(stars, rating, hovered_star, mixed));
    row().shrink().children(stars)
}

fn star_button(stars: u8, rating: Rating, hovered_star: Option<u8>, mixed: bool) -> El {
    let ink = match hovered_star {
        Some(hovered) if stars <= hovered => colors().text,
        None if stars <= rating.stars() => colors().muted,
        _ => colors().line_strong,
    };
    let clears = !mixed && rating.stars() == stars;
    let action = match clears {
        true => Action::Rate0,
        false => rate_action(stars),
    };
    compact_button(
        format!("mark-star-{stars}"),
        action_name(rate_action(stars)),
        size::STAR_BUTTON,
        action,
    )
    .on_hover_change(move |state: &mut State, inside, transaction| {
        transaction.instant();
        state.inspector.note_star_hover(stars, inside);
    })
    .child(text("★").font(type_::MARK_STAR).color(ink))
}

fn rate_action(stars: u8) -> Action {
    match stars {
        1 => Action::Rate1,
        2 => Action::Rate2,
        3 => Action::Rate3,
        4 => Action::Rate4,
        5 => Action::Rate5,
        _ => Action::Rate0,
    }
}

fn label_buttons(chosen: Option<ColorLabel>, mixed: bool) -> El {
    let buttons = LABELS
        .into_iter()
        .map(|label| label_button(label, chosen == Some(label), mixed));
    row().shrink().children(buttons)
}

fn label_button(label: ColorLabel, chosen: bool, mixed: bool) -> El {
    let (toggle, set) = label_actions(label);
    let action = match mixed {
        true => set,
        false => toggle,
    };
    let dot = el()
        .size(size::MARK_DOT, size::MARK_DOT)
        .radius(size::MARK_DOT / 2.0)
        .fill(theme::label_color(label));
    let dot = match chosen {
        true => dot.outline(size::MARK_RING, size::MARK_RING_OFFSET, colors().text),
        false => dot.opacity(size::UNCHECKED),
    };
    compact_button(
        format!("mark-label-{label:?}"),
        action_name(toggle),
        size::LABEL_BUTTON,
        action,
    )
    .child(dot)
}

fn label_actions(label: ColorLabel) -> (Action, Action) {
    match label {
        ColorLabel::Red => (Action::LabelRed, Action::SetLabelRed),
        ColorLabel::Yellow => (Action::LabelYellow, Action::SetLabelYellow),
        ColorLabel::Green => (Action::LabelGreen, Action::SetLabelGreen),
        ColorLabel::Blue => (Action::LabelBlue, Action::SetLabelBlue),
        ColorLabel::Purple => (Action::LabelPurple, Action::SetLabelPurple),
    }
}

fn tag_button(tagged: bool, mixed: bool) -> El {
    let action = match mixed {
        true => Action::SetTag,
        false => Action::ToggleTag,
    };
    compact_button(
        "mark-tag".to_owned(),
        action_name(Action::ToggleTag),
        size::TAG_BUTTON,
        action,
    )
    .child(tag_flag(tagged, size::FLAG))
}

fn compact_button(key: String, label: &str, width: f32, action: Action) -> El {
    mark_button(key, label.to_owned(), move |state, transaction| {
        state.apply_advancing(action, AutoAdvance::Suppressed, transaction);
    })
    .w(width)
    .shrink()
    .min_w(size::NARROWEST_MARK_BUTTON)
}

fn mixed_note() -> El {
    text("mixed")
        .key("marks-mixed")
        .font(type_::SMALL)
        .color(colors().dim)
        .min_w(0.0)
        .truncate()
}
