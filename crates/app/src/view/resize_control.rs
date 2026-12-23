use rune::{El, Tx, row};
use rune_kit::{NumberField, NumberFieldState, Switch};

use super::stops::{switch_stop, typing_stop};
use crate::state::{DraftSlot, Overlay, ResizeChoice, State};
use crate::theme::{kit, space};

#[derive(Clone, Copy)]
pub(super) enum ResizeTarget {
    Export,
    Send(DraftSlot),
}

impl ResizeTarget {
    fn toggle_choice(self, state: &mut State) {
        match self {
            ResizeTarget::Export => {
                if let Overlay::Export(dialog) = &mut state.overlay.top {
                    dialog.resize.toggle();
                }
            }
            ResizeTarget::Send(slot) => {
                if let Some(draft) = state.send_draft_mut(slot) {
                    draft.resize.toggle();
                }
            }
        }
    }

    fn long_edge_mut(self, state: &mut State) -> Option<&mut NumberFieldState> {
        match self {
            ResizeTarget::Export => match &mut state.overlay.top {
                Overlay::Export(dialog) => Some(&mut dialog.resize.long_edge),
                _ => None,
            },
            ResizeTarget::Send(slot) => state
                .send_draft_mut(slot)
                .map(|draft| &mut draft.resize.long_edge),
        }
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
        edit.toggle_choice(state);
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
        .on_edit_opt(move |state: &mut State| edit.long_edge_mut(state))
        .build(kit());
    typing_stop(control.field_key, input).grow(1.0).min_w(0.0)
}
