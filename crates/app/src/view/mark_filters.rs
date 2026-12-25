use photorig_core::{ColorLabel, Rating};
use rune::{Color, El, Icon, Tx, el, icon, row, text};

use super::detail_filters::detail_filter_button;
use super::glyphs;
use super::marks::{cover, grouped_thousands, label_dot};
use super::stops::ringed;
use crate::saved_filters::{flag_name, label_name};
use crate::state::{
    Choice, Filter, FlagOption, LabelOption, MarkFilter, MarkOption, Overlay, Photos, Standing,
    State, rating_position, unrejected_ratings,
};
use crate::theme::{self, colors, size, space, type_};

type ChangeMarks = fn(&mut State, &dyn Fn(&mut MarkFilter), &mut Tx);

const HEADER_CHANGE: ChangeMarks = |state, change, transaction| {
    state.change_mark_filter(change, transaction);
};
const DRAFT_CHANGE: ChangeMarks = |state, change, _| {
    state.change_saved_filter_draft_marks(change);
};

#[derive(Clone, Copy)]
pub(super) struct MarkCells<'a> {
    marks: &'a MarkFilter,
    counted_in: Option<&'a Photos>,
    key_prefix: &'static str,
    change: ChangeMarks,
}

impl<'a> MarkCells<'a> {
    pub(super) fn of_the_header(photos: &'a Photos, filter: &'a Filter) -> Self {
        Self {
            marks: &filter.marks,
            counted_in: Some(photos),
            key_prefix: "",
            change: HEADER_CHANGE,
        }
    }

    pub(super) fn of_a_draft(marks: &'a MarkFilter) -> Self {
        Self {
            marks,
            counted_in: None,
            key_prefix: "saved-",
            change: DRAFT_CHANGE,
        }
    }

    pub(super) fn flags(self) -> El {
        self.row_of(FlagOption::ALL.map(MarkOption::Flag))
    }

    pub(super) fn ratings(self) -> El {
        self.row_of(unrejected_ratings().map(MarkOption::Rating))
    }

    pub(super) fn labels(self) -> El {
        self.row_of(LabelOption::ALL.map(MarkOption::Label))
    }

    fn row_of(self, options: impl IntoIterator<Item = MarkOption>) -> El {
        let cells = options.into_iter().map(|option| self.cell(option));
        row().center_y().children(cells)
    }

    fn cell(self, option: MarkOption) -> El {
        let change = self.change;
        let (key, name) = key_and_name(option);
        let standing = self.marks.standing(option);
        let opacity = match standing {
            Standing::PassedOver => size::DISABLED,
            _ => 1.0,
        };
        let cell = el()
            .size(size::FILTER_CELL, size::FILTER_CELL)
            .radius(size::CHIP_RADIUS)
            .center()
            .child(option_mark(option, standing).opacity(opacity))
            .role("checkbox")
            .checked(standing == Standing::Picked)
            .hover_fill(colors().raised)
            .on_press(move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                let choice = match transaction.mods().cmd {
                    true => Choice::AddToPicks,
                    false => Choice::Pick,
                };
                change(state, &|marks| marks.choose(option, choice), transaction);
            })
            .on_secondary_press(move |state: &mut State, _, transaction: &mut Tx| {
                transaction.instant();
                change(
                    state,
                    &|marks| marks.choose(option, Choice::Hide),
                    transaction,
                );
            });
        let cell = match standing {
            Standing::Picked => cell.fill(colors().line_strong).label(name.clone()),
            Standing::Hidden => cell.child(slash()).label(format!("{name}, hidden")),
            Standing::Shown | Standing::PassedOver => cell.label(name.clone()),
        };
        let cell = match self.counted_in {
            Some(photos) => with_count(cell, name, count_of(photos, option)),
            None => ringed(cell.focusable(true).keyboard_focus_only()),
        };
        cell.key(format!("{}{key}", self.key_prefix))
    }
}

pub(super) fn mark_filters(photos: &Photos, filter: &Filter, overlay: &Overlay) -> El {
    let cells = MarkCells::of_the_header(photos, filter);
    row()
        .key("mark-filters")
        .gap(space::M)
        .center_y()
        .child(cells.flags())
        .child(divider())
        .child(lowest_rating_stars(photos, filter))
        .child(divider())
        .child(cells.labels())
        .child(divider())
        .child(detail_filter_button(filter, overlay))
        .child(clear_slot(filter))
}

fn divider() -> El {
    el().size(size::HAIRLINE, size::FILTER_DIVIDER)
        .fill(colors().line_strong)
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

pub(super) fn lowest_rating_stars(photos: &Photos, filter: &Filter) -> El {
    let stars = unrejected_ratings()
        .filter(|rating| rating.stars() > 0)
        .map(|rating| lowest_rating_star(photos, &filter.marks, rating));
    row().center_y().children(stars)
}

fn lowest_rating_star(photos: &Photos, marks: &MarkFilter, rating: Rating) -> El {
    let stars = rating.stars();
    let filled = match marks.lowest_rating() {
        Some(lowest) => stars <= lowest,
        None => marks.standing(MarkOption::Rating(rating)) == Standing::Picked,
    };
    let (glyph, ink) = match (filled, marks.ratings.is_unused()) {
        (true, _) => (&glyphs::STAR_FILLED, colors().text),
        (false, true) => (&glyphs::STAR, colors().muted),
        (false, false) => (&glyphs::STAR, colors().line_dim),
    };
    let name = match stars {
        1 => "1 star and up".to_owned(),
        5 => "5 stars".to_owned(),
        _ => format!("{stars} stars and up"),
    };
    let count = photos.counts().by_stars[rating_position(rating)..]
        .iter()
        .sum();
    let star = el()
        .key(format!("filter-star-{stars}"))
        .size(size::FILTER_STAR, size::FILTER_CELL)
        .center()
        .child(icon(glyph, size::ICON).color(ink))
        .role("button")
        .label(name.clone())
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_mark_filter(|marks| marks.toggle_at_least(stars), transaction);
        });
    with_count(star, name, count)
}

fn with_count(control: El, name: String, count: usize) -> El {
    control.help(name).help_keys([grouped_thousands(count)])
}

fn count_of(photos: &Photos, option: MarkOption) -> usize {
    let counts = photos.counts();
    match option {
        MarkOption::Flag(FlagOption::Tagged) => counts.tagged_in_scope,
        MarkOption::Flag(FlagOption::Untagged) => counts.untagged_in_scope(),
        MarkOption::Flag(FlagOption::Rejected) => {
            counts.by_stars[rating_position(Rating::REJECTED)]
        }
        MarkOption::Rating(rating) => counts.by_stars[rating_position(rating)],
        MarkOption::Label(label) => counts.by_label[label.position()],
    }
}

fn slash() -> El {
    let line = |glyph, ink| {
        cover()
            .center()
            .child(icon(glyph, size::FILTER_CELL).color(ink))
    };
    cover()
        .child(line(&glyphs::SLASH_GAP, colors().sheet))
        .child(line(&glyphs::SLASH, colors().text))
}

fn option_mark(option: MarkOption, standing: Standing) -> El {
    match option {
        MarkOption::Label(LabelOption::Label(label)) if standing == Standing::Hidden => el()
            .size(size::HIDDEN_DOT, size::HIDDEN_DOT)
            .radius(size::HIDDEN_DOT / 2.0)
            .fill(theme::label_color(label)),
        MarkOption::Flag(flag) => {
            el().child(icon(flag_glyph(flag), size::FILTER_FLAG).color(colors().muted))
        }
        MarkOption::Rating(rating) => text(rating.stars().to_string())
            .font(type_::MONO)
            .color(colors().text),
        MarkOption::Label(LabelOption::Label(label)) => label_dot(label),
        MarkOption::Label(LabelOption::NoLabel) => el()
            .size(size::DOT, size::DOT)
            .radius(size::DOT / 2.0)
            .border(size::HAIRLINE, colors().dim),
    }
}

fn flag_glyph(flag: FlagOption) -> &'static Icon {
    match flag {
        FlagOption::Tagged => &glyphs::TAGGED_FLAG,
        FlagOption::Untagged => &glyphs::UNTAGGED_FLAG,
        FlagOption::Rejected => &glyphs::REJECTED_FLAG,
    }
}

fn key_and_name(option: MarkOption) -> (String, String) {
    match option {
        MarkOption::Flag(flag) => {
            let name = flag_name(flag);
            (format!("filter-{}", name.to_lowercase()), name.to_owned())
        }
        MarkOption::Rating(rating) => {
            let stars = rating.stars();
            let name = match stars {
                0 => "No stars".to_owned(),
                1 => "1 star".to_owned(),
                _ => format!("{stars} stars"),
            };
            (format!("filter-rating-{stars}"), name)
        }
        MarkOption::Label(label) => (label_key(label).to_owned(), label_name(label).to_owned()),
    }
}

fn label_key(option: LabelOption) -> &'static str {
    match option {
        LabelOption::Label(ColorLabel::Red) => "filter-red",
        LabelOption::Label(ColorLabel::Yellow) => "filter-yellow",
        LabelOption::Label(ColorLabel::Green) => "filter-green",
        LabelOption::Label(ColorLabel::Blue) => "filter-blue",
        LabelOption::Label(ColorLabel::Purple) => "filter-purple",
        LabelOption::NoLabel => "filter-no-label",
    }
}
