use rune::{El, Tx, col, icon, row, text};
use rune_theme_opencode::icons;

use super::Panel;
use super::fields::{labelled_field, template_mark};
use crate::metadata::{Field, FoldedGroup, Shared};
use crate::state::State;
use crate::theme::{colors, size, space, type_};

pub(super) fn folded_group(panel: &Panel, group: FoldedGroup) -> El {
    let open = panel.state.sidebar_layout.open_groups.contains(&group);
    let body = col()
        .w_full()
        .gap(space::L)
        .child(header(panel, group, open));
    match open {
        true => body.children(
            group
                .fields()
                .iter()
                .map(|&field| labelled_field(panel, field)),
        ),
        false => body,
    }
}

fn header(panel: &Panel, group: FoldedGroup, open: bool) -> El {
    let chevron = match open {
        true => &icons::CHEVRON_DOWN,
        false => &icons::CHEVRON_RIGHT,
    };
    let differs = group
        .fields()
        .iter()
        .any(|&field| panel.template_value_where_different(field).is_some());
    let summary = (!open)
        .then(|| set_values(panel, group.fields()))
        .map(|values| {
            text(values)
                .font(type_::SECONDARY)
                .color(colors().dim)
                .grow(1.0)
                .min_w(0.0)
                .truncate()
        });
    row()
        .key(format!("group-{}", group.title()))
        .role("button")
        .label(group.title())
        .w_full()
        .h(size::FIELD)
        .gap(space::M)
        .center_y()
        .child(icon(chevron, size::ICON).color(colors().dim))
        .child(
            text(group.title())
                .font(type_::SECONDARY)
                .color(colors().muted),
        )
        .children(differs.then(template_mark))
        .children(summary)
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_group(group);
        })
}

fn set_values(panel: &Panel, fields: &[Field]) -> String {
    fields
        .iter()
        .filter_map(|&field| match panel.shared_text(field) {
            Shared::Same(value) => (!value.is_empty()).then_some(value),
            Shared::Differs => None,
        })
        .collect::<Vec<_>>()
        .join(" · ")
}
