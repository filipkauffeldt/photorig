use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Placement, popover};

use super::mark_filters::{clear_slot, label_options, star_options, tag_options};
use crate::state::{Filter, Overlay, Photos, State};
use crate::theme::{colors, kit, size, space, type_};

const FILTER_BUTTON: &str = "filter-button";
pub(super) const FILTER_POPOVER_CORNER: &str = "filter-popover-corner";

pub(super) fn filter_button(filter: &Filter, overlay: &Overlay) -> El {
    let hiding_groups = filter.marks.groups_hiding_something();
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

pub(super) fn filter_popover(photos: &Photos, filter: &Filter) -> El {
    let tags_and_clear = row()
        .w_full()
        .center_y()
        .child(tag_options(photos, filter))
        .child(spacer())
        .child(clear_slot(filter));
    let surface = col()
        .key("filter-popover")
        .w(size::FILTER_POPOVER)
        .px(space::L)
        .py(space::L)
        .gap(space::M)
        .child(tags_and_clear)
        .child(star_options(photos, filter))
        .child(label_options(photos, filter))
        .child(corner_the_notices_sit_beside());
    let surface = popover::raised(kit(), surface, size::SHEET_RADIUS).modal_tx(
        true,
        |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        },
    );
    popover::anchored(
        kit(),
        surface,
        FILTER_BUTTON,
        Placement::BottomEnd,
        space::S,
    )
}

fn corner_the_notices_sit_beside() -> El {
    el().key(FILTER_POPOVER_CORNER)
        .pin(Some(0.0), None, None, Some(0.0))
}
