use rune::{El, Tx, row};
use rune_kit::{NumberField, Switch};

use super::stops::{switch_stop, typing_stop};
use crate::state::{DraftSlot, ResizeChoice, State};
use crate::theme::{kit, space};

#[derive(Clone, Copy)]
pub(super) enum ResizeTarget {
    Export,
    Send(DraftSlot),
}

fn choice_of(state: &mut State, target: ResizeTarget) -> &mut ResizeChoice {
    match target {
        ResizeTarget::Export => &mut state.export_dialog.resize,
        ResizeTarget::Send(slot) => &mut state.send_draft_mut(slot).resize,
    }
}

pub(super) struct ResizeControl<'choice> {
    pub(super) choice: &'choice ResizeChoice,
    pub(super) edit: ResizeTarget,
    pub(super) toggle_key: &'static str,
    pub(super) field_key: &'static str,
}

pub(super) fn resize_control(control: ResizeControl) -> El {
    let edit = control.edit;
    let switch = Switch::new(control.choice.enabled)
        .label("Resize")
        .hide_label();
    let toggle = move |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        choice_of(state, edit).toggle();
    };
    let switch = switch_stop(control.toggle_key, switch, toggle);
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
        .on_edit(move |state: &mut State| &mut choice_of(state, edit).long_edge)
        .build(kit());
    typing_stop(control.field_key, input).grow(1.0).min_w(0.0)
}
