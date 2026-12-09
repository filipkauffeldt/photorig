use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Switch};

use crate::state::{State, UpdatePlace};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::stops::{ringed, switch_stop};
use crate::view::update_status::{update_reading, update_status};

pub(crate) const UPDATE_CONTROLS: &str = "update-controls";
const DEVELOPMENT_BUILD: &str = "Update checks are off in development builds";

pub(super) fn update_controls(state: &State) -> El {
    let controls = col()
        .key(UPDATE_CONTROLS)
        .w(size::UPDATE_CONTROLS)
        .gap(space::S);
    match state.updates.can_check() {
        false => controls.child(
            text(DEVELOPMENT_BUILD)
                .font(type_::SECONDARY)
                .color(colors().muted),
        ),
        true => controls
            .child(check_row(state))
            .children(shared_update_status(state)),
    }
}

fn shared_update_status(state: &State) -> Option<El> {
    let reading = update_reading(state, UpdatePlace::About)?;
    Some(update_status(state, &reading, UpdatePlace::About))
}

fn check_row(state: &State) -> El {
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(check_now_button(state))
        .child(spacer())
        .child(
            text("Check at startup")
                .font(type_::BODY)
                .color(colors().muted),
        )
        .child(startup_switch(state))
}

fn check_now_button(state: &State) -> El {
    let button = Button::new("Check for updates")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.check_for_updates_now();
        })
        .build(kit());
    let button = ringed(button).key("check-for-updates");
    match state.updates.status.is_busy() {
        true => button.inert().opacity(size::DISABLED),
        false => button,
    }
}

fn startup_switch(state: &State) -> El {
    let switch = Switch::new(state.settings.updates.check_at_startup == Some(true))
        .label("Check at startup")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_update_checks_at_startup();
    };
    switch_stop("update-startup-switch", switch, toggle)
}
