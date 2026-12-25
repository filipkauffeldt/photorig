use photorig_core::{ColorLabel, Rating};
use rune::{Color, El, Icon, Tx, el, icon, row, text};

use super::detail_filters::detail_filter_button;
use super::glyphs;
use super::marks::{label_dot, rejected_mark, tag_flag};
use crate::state::{
    Filter, LabelOption, MarkFilter, Overlay, Photos, State, TagOption, filterable_ratings,
    rating_position,
};
use crate::theme::{colors, size, space, type_};

pub(super) fn mark_filters(photos: &Photos, filter: &Filter, overlay: &Overlay) -> El {
    row()
        .key("mark-filters")
        .gap(space::L)
        .center_y()
        .child(tag_options(photos, filter))
        .child(star_options(photos, filter))
        .child(label_options(photos, filter))
        .child(detail_filter_button(filter, overlay))
        .child(clear_slot(filter))
}

pub(super) fn clear_slot(filter: &Filter) -> El {
    let clear = clear_action(
        "filter-clear",
        filter.has_header_filters(),
        State::clear_header_filters,
    );
    row().w(size::FILTER_CLEAR).justify_end().child(clear)
}

pub(super) fn clear_action(key: &str, shown: bool, clear: fn(&mut State, &mut Tx)) -> El {
    let label = text("Clear").font(type_::SECONDARY);
    match shown {
        true => label
            .key(key.to_owned())
            .color(colors().muted)
            .role("button")
            .hover_fill(colors().raised)
            .hit()
            .on_press(move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                clear(state, transaction);
            }),
        false => label.key(format!("{key}-space")).color(Color::TRANSPARENT),
    }
}

pub(super) fn tag_options(photos: &Photos, filter: &Filter) -> El {
    let marks = &filter.marks;
    let counts = photos.counts();
    let options = [
        (TagOption::Tagged, "Tagged", counts.tagged_in_scope),
        (TagOption::Untagged, "Untagged", counts.untagged_in_scope()),
    ]
    .map(|(option, name, count)| {
        let key = format!("filter-{}", name.to_lowercase());
        let content = tag_flag(option == TagOption::Tagged, size::FLAG);
        option_cell(&key, content, marks.is_tag_checked(option), name, count).on_press(
            move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.change_mark_filter(|marks| marks.toggle_tag(option), transaction);
            },
        )
    });
    group_of_options(
        GroupIcon {
            key: "filter-tags",
            name: "Tag filter",
            glyph: &glyphs::TAG,
        },
        marks.tags.enabled,
        options,
        |marks| marks.tags.toggle_group(),
    )
}

pub(super) fn star_options(photos: &Photos, filter: &Filter) -> El {
    let group = &filter.marks.stars;
    let counts = photos.counts();
    let options = filterable_ratings().map(|rating| {
        let (key, name) = rating_key_and_name(rating);
        option_cell(
            &key,
            rating_option_mark(rating),
            filter.marks.is_rating_checked(rating),
            &name,
            counts.by_stars[rating_position(rating)],
        )
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_mark_filter(|marks| marks.toggle_rating(rating), transaction);
        })
    });
    group_of_options(
        GroupIcon {
            key: "filter-stars",
            name: "Star filter",
            glyph: &glyphs::STAR,
        },
        group.enabled,
        options,
        |marks| marks.stars.toggle_group(),
    )
}

pub(super) fn label_options(photos: &Photos, filter: &Filter) -> El {
    let marks = &filter.marks;
    let group = &marks.labels;
    let counts = photos.counts();
    let options = LabelOption::ALL.into_iter().map(|option| {
        let (key, name) = label_key_and_name(option);
        let count = counts.by_label[option.position()];
        option_cell(
            key,
            label_mark(option),
            marks.is_label_checked(option),
            name,
            count,
        )
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_mark_filter(|marks| marks.toggle_label(option), transaction);
        })
    });
    group_of_options(
        GroupIcon {
            key: "filter-labels",
            name: "Label filter",
            glyph: &glyphs::CIRCLE,
        },
        group.enabled,
        options,
        |marks| marks.labels.toggle_group(),
    )
}

struct GroupIcon {
    key: &'static str,
    name: &'static str,
    glyph: &'static Icon,
}

fn group_of_options(
    group_icon: GroupIcon,
    enabled: bool,
    options: impl IntoIterator<Item = El>,
    toggle: fn(&mut MarkFilter),
) -> El {
    let ink = match enabled {
        true => colors().text,
        false => colors().line_dim,
    };
    let toggle_icon = el()
        .key(group_icon.key)
        .size(size::FILTER_CELL, size::FILTER_CELL)
        .radius(size::CHIP_RADIUS)
        .center()
        .child(icon(group_icon.glyph, size::ICON).color(ink))
        .role("switch")
        .checked(enabled)
        .label(group_icon.name)
        .hover_fill(colors().raised)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_mark_filter(toggle, transaction);
        });
    let dimmed_when_off = match enabled {
        true => 1.0,
        false => size::DISABLED,
    };
    row()
        .center_y()
        .gap(space::S)
        .child(toggle_icon)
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

pub(super) fn rating_option_mark(rating: Rating) -> El {
    match rating.is_rejected() {
        true => rejected_mark(size::REJECTED_MARK, colors().text),
        false => text(rating.stars().to_string())
            .font(type_::MONO)
            .color(colors().text),
    }
}

pub(super) fn rating_key_and_name(rating: Rating) -> (String, String) {
    let stars = rating.stars();
    match rating.is_rejected() {
        true => ("filter-rejected".to_owned(), "Rejected".to_owned()),
        false => (format!("filter-star-{stars}"), format!("{stars} stars")),
    }
}

pub(super) fn label_mark(option: LabelOption) -> El {
    match option {
        LabelOption::Label(label) => label_dot(label),
        LabelOption::NoLabel => el()
            .size(size::DOT, size::DOT)
            .radius(size::DOT / 2.0)
            .fill(colors().line_dim),
    }
}

pub(super) fn label_key_and_name(option: LabelOption) -> (&'static str, &'static str) {
    match option {
        LabelOption::Label(ColorLabel::Red) => ("filter-red", "Red"),
        LabelOption::Label(ColorLabel::Yellow) => ("filter-yellow", "Yellow"),
        LabelOption::Label(ColorLabel::Green) => ("filter-green", "Green"),
        LabelOption::Label(ColorLabel::Blue) => ("filter-blue", "Blue"),
        LabelOption::Label(ColorLabel::Purple) => ("filter-purple", "Purple"),
        LabelOption::NoLabel => ("filter-no-label", "No label"),
    }
}
