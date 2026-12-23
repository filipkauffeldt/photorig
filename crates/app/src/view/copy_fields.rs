use rune::{El, ScrollSpec, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, Placement, popover};

use crate::metadata::{Field, field_slug, full_field_label};
use crate::settings::{CopyFields, Settings};
use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

const MOST_ROWS_SHOWN: usize = 12;
pub(super) const COPY_FIELDS_CORNER: &str = "copy-fields-corner";

pub(super) fn copy_fields_popover(settings: &Settings) -> El {
    let rows = col().w_full().children(
        Field::ALL
            .into_iter()
            .map(|field| field_row(settings, field)),
    );
    let list = col()
        .key("copy-fields-list")
        .w_full()
        .max_h(MOST_ROWS_SHOWN as f32 * size::FIELD)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(rows);
    let surface = col()
        .key("copy-fields-popover")
        .w(size::COPY_FIELDS_POPOVER)
        .px(space::M)
        .py(space::M)
        .gap(space::S)
        .child(everything_or_nothing())
        .child(overlay_scrolled(list))
        .child(corner_the_notices_sit_beside());
    let surface = popover::raised(kit(), surface, size::SHEET_RADIUS)
        .modal(true, |state: &mut State| state.close_overlay());
    popover::anchored(kit(), surface, "copy-fields", Placement::TopEnd, space::S)
}

fn corner_the_notices_sit_beside() -> El {
    el().key(COPY_FIELDS_CORNER)
        .pin(Some(0.0), None, None, Some(0.0))
}

fn everything_or_nothing() -> El {
    let button = |label: &'static str, key: &'static str, fields: fn() -> CopyFields| {
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .on_press(move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.set_copy_fields(fields());
            })
            .build(kit())
            .key(key)
    };
    row()
        .w_full()
        .gap(space::XS)
        .child(button("All", "copy-fields-all", CopyFields::all))
        .child(button("None", "copy-fields-none", CopyFields::none))
        .child(spacer())
}

fn field_row(settings: &Settings, field: Field) -> El {
    let checked = settings.copy_fields.contains(field);
    let label = full_field_label(field);
    let checkbox = Checkbox::new(checked)
        .label(label.to_owned())
        .hide_label()
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_copy_field(field);
        })
        .build(kit())
        .pr(size::CHECKBOX_TRAILING_GAP)
        .key(format!("copy-field-{}", field_slug(field)));
    row()
        .w_full()
        .h(size::FIELD)
        .px(space::S)
        .gap(space::L)
        .center_y()
        .child(checkbox)
        .child(text(label).font(type_::SECONDARY).color(colors().muted))
}
