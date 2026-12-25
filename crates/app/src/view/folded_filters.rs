use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Placement, popover};

use super::detail_filters::{DETAIL_FILTER_BUTTON, detail_filter_rows};
use super::mark_filters::{MarkCells, clear_action, clear_slot, lowest_rating_stars};
use crate::state::{Browsing, Filter, Overlay, Photos, State};
use crate::theme::{colors, kit, size, space, type_};

const FILTER_BUTTON: &str = "filter-button";
pub(super) const FILTER_POPOVER_CORNER: &str = "filter-popover-corner";

pub(super) fn filter_button(filter: &Filter, overlay: &Overlay) -> El {
    let hiding_groups = filter.marks.groups_in_use() + filter.details.groups_hiding_something();
    Button::new("Filter")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .expanded(matches!(overlay, Overlay::Filters))
        .label_with(move |style, _| name_and_count(style, hiding_groups))
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_filter_popover();
        })
        .build(kit())
        .key(FILTER_BUTTON)
        .w(size::FILTER_BUTTON)
}

fn name_and_count(style: rune::TextStyle, hiding_groups: usize) -> El {
    let ink = match hiding_groups {
        0 => colors().muted,
        _ => colors().text,
    };
    let count = (hiding_groups > 0).then(|| {
        text(hiding_groups.to_string())
            .key("filter-count")
            .font(type_::MONO)
            .color(colors().dim)
    });
    row()
        .gap(space::S)
        .center_y()
        .child(text("Filter").font(style).color(ink))
        .child(row().w(size::FILTER_COUNT).children(count))
}

pub(super) fn filter_popover(state: &State) -> El {
    match state.header_is_folded() {
        true => popover_under(
            FILTER_BUTTON,
            every_filter_row(&state.photos, &state.browsing),
        ),
        false => popover_under(
            DETAIL_FILTER_BUTTON,
            [detail_rows_with_their_clear(&state.photos, &state.browsing)],
        ),
    }
}

fn every_filter_row(photos: &Photos, browsing: &Browsing) -> [El; 4] {
    let filter = browsing.filter();
    let cells = MarkCells::of_the_header(photos, filter);
    let flags_and_clear = row()
        .w_full()
        .center_y()
        .child(cells.flags())
        .child(spacer())
        .child(clear_slot(filter));
    [
        flags_and_clear,
        lowest_rating_stars(photos, filter),
        cells.labels(),
        detail_filter_rows(photos, filter, browsing.range_inputs(), None),
    ]
}

fn detail_rows_with_their_clear(photos: &Photos, browsing: &Browsing) -> El {
    let filter = browsing.filter();
    let clear = clear_action(
        "detail-filter-clear",
        !filter.details.is_unused(),
        State::clear_detail_filters,
    );
    detail_filter_rows(photos, filter, browsing.range_inputs(), Some(clear))
}

fn popover_under(button: &'static str, rows: impl IntoIterator<Item = El>) -> El {
    let surface = col()
        .key("filter-popover")
        .w(size::FILTER_POPOVER)
        .px(space::L)
        .py(space::L)
        .gap(space::M)
        .children(rows)
        .child(corner_the_notices_sit_beside());
    let surface = popover::raised(kit(), surface, size::SHEET_RADIUS).modal_tx(
        true,
        |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        },
    );
    popover::anchored(kit(), surface, button, Placement::BottomEnd, space::S)
}

fn corner_the_notices_sit_beside() -> El {
    el().key(FILTER_POPOVER_CORNER)
        .pin(Some(0.0), None, None, Some(0.0))
}
