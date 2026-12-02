use rune::{El, Tx, el, row};
use rune_kit::{NumberField, Switch};

use crate::state::{ResizeChoice, State};
use crate::theme::{kit, space};

pub(super) struct ResizeControl<'choice> {
    pub(super) choice: &'choice ResizeChoice,
    pub(super) edit: fn(&mut State) -> &mut ResizeChoice,
    pub(super) toggle_key: &'static str,
    pub(super) field_key: &'static str,
}

pub(super) fn resize_control(control: ResizeControl) -> El {
    let edit = control.edit;
    let switch = Switch::new(control.choice.enabled)
        .label("Resize")
        .hide_label()
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            edit(state).toggle();
        })
        .build(kit())
        .key(control.toggle_key);
    let field = control.choice.enabled.then(|| long_edge_field(&control));
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::L)
        .center_y()
        .child(switch)
        .children(field)
}

fn long_edge_field(control: &ResizeControl) -> El {
    let edit = control.edit;
    let input = NumberField::new(&control.choice.long_edge)
        .label("Resize long edge")
        .integer()
        .max(10_000.0)
        .suffix("px")
        .width(None)
        .on_edit(move |state: &mut State| &mut edit(state).long_edge)
        .build(kit());
    el().key(control.field_key)
        .grow(1.0)
        .min_w(0.0)
        .child(input)
}
