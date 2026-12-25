use rune::{El, ScrollSpec, Tx, col, row, spacer, text};
use rune_kit::{Checkbox, IconButton, IconButtonVariant, TextInput};

use super::glyphs;
use super::mark_filters::MarkCells;
use super::marks::grouped_thousands;
use super::overlay_scroll::overlay_scrolled;
use super::stops::ringed;
use crate::state::{Filter, MarkFilter, Overlay, Photos, RangeBound, RangeInputs, State};
use crate::theme::{colors, kit, size, space, type_};

pub(super) const DETAIL_FILTER_BUTTON: &str = "detail-filter-button";
const LENS_ROWS_SHOWN: usize = 5;

pub(super) fn detail_filter_button(filter: &Filter, overlay: &Overlay) -> El {
    IconButton::new(&glyphs::FILTER)
        .variant(IconButtonVariant::GhostMuted)
        .side(size::DOT_BUTTON)
        .pressed(filter.details.groups_hiding_something() > 0 || stars_cannot_show(&filter.marks))
        .expanded(matches!(overlay, Overlay::Filters))
        .label("More filters")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_filter_popover();
        })
        .build(kit())
        .key(DETAIL_FILTER_BUTTON)
}

pub(super) fn detail_filter_rows(
    photos: &Photos,
    filter: &Filter,
    inputs: &RangeInputs,
    beside_no_caption: Option<El>,
) -> El {
    let time_hint = match photos.counts().shot_on_several_days() {
        true => "yyyy-mm-dd hh:mm",
        false => "hh:mm",
    };
    let iso_fields = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S)
        .child(bound_field(inputs, RangeBound::IsoFrom, "ISO from", "from"))
        .child(bound_field(inputs, RangeBound::IsoTo, "ISO to", "to"));
    let taken_from = bound_field(inputs, RangeBound::TakenFrom, "Taken from", time_hint);
    let taken_to = bound_field(inputs, RangeBound::TakenTo, "Taken to", time_hint);
    col()
        .key("detail-filters")
        .w_full()
        .gap(space::S)
        .child(labelled(
            "Stars",
            MarkCells::of_the_header(photos, filter).ratings(),
        ))
        .children(lens_list(photos, filter))
        .child(labelled("ISO", iso_fields))
        .child(labelled("From", taken_from))
        .child(labelled("To", taken_to))
        .child(
            row()
                .w_full()
                .center_y()
                .child(no_caption_checkbox(filter))
                .child(spacer())
                .children(beside_no_caption),
        )
}

fn stars_cannot_show(marks: &MarkFilter) -> bool {
    !marks.ratings.is_unused() && marks.star_bound().is_none()
}

fn labelled(name: &'static str, control: El) -> El {
    let label = text(name).font(type_::SECONDARY).color(colors().dim);
    row()
        .w_full()
        .gap(space::S)
        .center_y()
        .child(row().w(size::DETAIL_FILTER_LABEL).child(label))
        .child(control)
}

fn bound_field(
    inputs: &RangeInputs,
    bound: RangeBound,
    name: &'static str,
    hint: &'static str,
) -> El {
    let edit = inputs.edit(bound);
    let field = TextInput::new(edit)
        .label(name)
        .placeholder(hint)
        .invalid(inputs.shows_as_wrong(bound))
        .width(None)
        .on_edit(move |state: &mut State| state.browsing.range_field_mut(bound))
        .on_change(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.filter_by_range_field(bound, transaction);
        })
        .on_submit(|_: &mut State, transaction: &mut Tx| transaction.blur())
        .on_focus_change(move |state: &mut State, focused, transaction: &mut Tx| {
            if !focused {
                transaction.instant();
                state.browsing.leave_range_field(bound);
            }
        })
        .build(kit());
    col()
        .key(match bound {
            RangeBound::IsoFrom => "filter-iso-from",
            RangeBound::IsoTo => "filter-iso-to",
            RangeBound::TakenFrom => "filter-taken-from",
            RangeBound::TakenTo => "filter-taken-to",
        })
        .grow(1.0)
        .min_w(0.0)
        .child(field)
}

fn no_caption_checkbox(filter: &Filter) -> El {
    Checkbox::new(filter.details.no_caption)
        .label("No caption")
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_no_caption_filter(transaction);
        })
        .build(kit())
        .key("filter-no-caption")
}

fn lens_list(photos: &Photos, filter: &Filter) -> Option<El> {
    let found = &photos.counts().by_lens;
    let chosen = filter.details.lens.as_deref();
    let chosen_but_gone = chosen.filter(|lens| !found.contains_key(*lens));
    let lenses: Vec<(&str, usize)> = found
        .iter()
        .map(|(lens, &count)| (lens.as_str(), count))
        .chain(chosen_but_gone.map(|lens| (lens, 0)))
        .collect();
    if lenses.is_empty() {
        return None;
    }
    let rows = lenses
        .into_iter()
        .enumerate()
        .map(|(position, (lens, count))| lens_row(position, lens, count, chosen == Some(lens)));
    let list = col()
        .key("lens-list")
        .w_full()
        .max_h(LENS_ROWS_SHOWN as f32 * size::LENS_ROW)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .children(rows);
    let title = text("Lens").font(type_::SECONDARY).color(colors().dim);
    Some(
        col()
            .w_full()
            .gap(space::XS)
            .child(title)
            .child(overlay_scrolled(list)),
    )
}

fn lens_row(position: usize, lens: &str, count: usize, chosen: bool) -> El {
    let name = text(lens.to_owned())
        .grow(1.0)
        .min_w(0.0)
        .truncate()
        .font(type_::SECONDARY)
        .color(colors().text);
    let count_text = grouped_thousands(count);
    let help = format!("{lens} · {count_text}");
    let toggled = lens.to_owned();
    let entry = row()
        .w_full()
        .h(size::LENS_ROW)
        .px(space::S)
        .gap(space::M)
        .center_y()
        .radius(size::CHIP_RADIUS)
        .child(name)
        .child(text(count_text).font(type_::MONO).color(colors().dim))
        .role("checkbox")
        .checked(chosen)
        .label(lens.to_owned())
        .help(help)
        .hover_fill(colors().raised)
        .focusable(true)
        .keyboard_focus_only()
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_lens_filter(&toggled, transaction);
        });
    let entry = match chosen {
        true => entry.fill(colors().hover),
        false => entry,
    };
    ringed(entry).key(format!("lens{position}"))
}
