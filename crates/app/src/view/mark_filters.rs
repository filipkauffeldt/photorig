use cull_core::ColorLabel;
use rune::{El, Tx, el, row, text};

use super::header::pill;
use super::marks::{label_dot, tag_square};
use crate::state::{LabelOption, MOST_STARS, State, TagOption};
use crate::theme::{colors, size, space, type_};

pub(super) fn mark_filters(state: &State) -> El {
    row()
        .gap(space::XL)
        .center_y()
        .child(all_pill(state))
        .child(tag_options(state))
        .child(star_options(state))
        .child(label_options(state))
}

fn all_pill(state: &State) -> El {
    pill(
        "All",
        Some(state.counts.in_scope),
        !state.filter.filters_marks(),
    )
    .on_press_tx(|state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.filter.clear_mark_filters();
        state.refresh_order(transaction);
    })
    .build(crate::theme::kit())
    .key("filter-all")
}

fn tag_options(state: &State) -> El {
    let marks = &state.filter.marks;
    let counts = &state.counts;
    let options = [
        (TagOption::Tagged, "Tagged", counts.tagged_in_scope),
        (TagOption::Untagged, "Untagged", counts.untagged_in_scope()),
    ];
    row()
        .center_y()
        .children(options.map(|(option, name, count)| {
            let key = format!("filter-{}", name.to_lowercase());
            let content = tag_square(option == TagOption::Tagged);
            option_cell(&key, content, marks.is_tag_checked(option), name, count).on_press_tx(
                move |state: &mut State, transaction: &mut Tx| {
                    transaction.instant();
                    state.change_mark_filter(|marks| marks.toggle_tag(option), transaction);
                },
            )
        }))
}

fn star_options(state: &State) -> El {
    let group = &state.filter.marks.stars;
    let options = (0..=MOST_STARS).map(|stars| {
        let content = text(stars.to_string())
            .font(type_::MONO)
            .color(colors().text);
        let name = format!("{stars} stars");
        let count = state.counts.by_stars[stars];
        option_cell(
            &format!("filter-star-{stars}"),
            content,
            group.is_checked(stars),
            &name,
            count,
        )
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_mark_filter(|marks| marks.stars.toggle(stars), transaction);
        })
    });
    group_of_options(
        "filter-stars",
        "Star filter",
        group.enabled,
        options,
        |marks| marks.stars.toggle_group(),
    )
}

fn label_options(state: &State) -> El {
    let group = &state.filter.marks.labels;
    let options = LabelOption::ALL.into_iter().map(|option| {
        let (key, name) = label_key_and_name(option);
        let count = state.counts.by_label[option.position()];
        option_cell(
            key,
            label_mark(option),
            state.filter.marks.is_label_checked(option),
            name,
            count,
        )
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_mark_filter(|marks| marks.toggle_label(option), transaction);
        })
    });
    group_of_options(
        "filter-labels",
        "Label filter",
        group.enabled,
        options,
        |marks| marks.labels.toggle_group(),
    )
}

fn group_of_options(
    toggle_key: &'static str,
    toggle_name: &'static str,
    enabled: bool,
    options: impl Iterator<Item = El>,
    toggle: fn(&mut crate::state::MarkFilter),
) -> El {
    let switch = el()
        .key(toggle_key)
        .size(size::FILTER_CELL, size::FILTER_CELL)
        .radius(size::CHIP_RADIUS)
        .center()
        .child(tag_square(enabled))
        .role("switch")
        .label(toggle_name)
        .hover_fill(colors().raised)
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_mark_filter(toggle, transaction);
        });
    let dimmed_when_off = match enabled {
        true => 1.0,
        false => size::DISABLED,
    };
    row()
        .center_y()
        .gap(space::XXS)
        .child(switch)
        .child(row().center_y().opacity(dimmed_when_off).children(options))
}

fn option_cell(key: &str, content: El, checked: bool, name: &str, count: usize) -> El {
    let shown = match checked {
        true => 1.0,
        false => size::UNCHECKED,
    };
    el().key(key.to_owned())
        .size(size::FILTER_CELL, size::FILTER_CELL)
        .radius(size::CHIP_RADIUS)
        .center()
        .child(content.opacity(shown))
        .role("checkbox")
        .label(name.to_owned())
        .help(format!("{name} · {count}"))
        .hover_fill(colors().raised)
}

fn label_mark(option: LabelOption) -> El {
    match option {
        LabelOption::Label(label) => label_dot(label),
        LabelOption::NoLabel => el()
            .size(size::DOT, size::DOT)
            .radius(size::DOT / 2.0)
            .fill(colors().dim),
    }
}

fn label_key_and_name(option: LabelOption) -> (&'static str, &'static str) {
    match option {
        LabelOption::Label(ColorLabel::Red) => ("filter-red", "Red"),
        LabelOption::Label(ColorLabel::Yellow) => ("filter-yellow", "Yellow"),
        LabelOption::Label(ColorLabel::Green) => ("filter-green", "Green"),
        LabelOption::Label(ColorLabel::Blue) => ("filter-blue", "Blue"),
        LabelOption::Label(ColorLabel::Purple) => ("filter-purple", "Purple"),
        LabelOption::NoLabel => ("filter-no-label", "No label"),
    }
}
