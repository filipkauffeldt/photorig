use photorig_update::DevIdentity;
use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Switch};

use crate::dev_builds::short_commit;
use crate::settings::Settings;
use crate::state::{State, UpdatePlace, Updates};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::stops::switch_stop;
use crate::view::update_status::{update_reading, update_status};

pub(crate) const UPDATE_CONTROLS: &str = "update-controls";
const DEVELOPMENT_BUILD: &str = "Development build";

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
            .child(check_row(&state.settings, &state.updates))
            .children(shared_update_status(state)),
    }
}

fn shared_update_status(state: &State) -> Option<El> {
    let reading = update_reading(state, UpdatePlace::About)?;
    Some(update_status(state, &reading, UpdatePlace::About))
}

/// Which build runs, such as `main · 5aa8edb · 23 Dec 14:05`.
pub(super) fn build_line(running: &DevIdentity) -> String {
    let commit = short_commit(&running.commit);
    let built = i64::try_from(running.built)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .map(|time| time.with_timezone(&chrono::Local).format(" · %-d %b %H:%M"));
    match built {
        Some(built) => format!("main · {commit}{built}"),
        None => format!("main · {commit}"),
    }
}

fn check_row(settings: &Settings, updates: &Updates) -> El {
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(check_now_button(updates))
        .child(spacer())
        .child(
            text("Check at startup")
                .font(type_::BODY)
                .color(colors().muted),
        )
        .child(startup_switch(settings))
}

fn check_now_button(updates: &Updates) -> El {
    Button::new("Check for updates")
        .variant(ButtonVariant::Neutral)
        .disabled(updates.status.is_busy())
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.updates.check_for_updates_now();
        })
        .build(kit())
        .key("check-for-updates")
}

fn startup_switch(settings: &Settings) -> El {
    let switch = Switch::new(settings.updates.check_at_startup == Some(true))
        .label("Check at startup")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_update_checks_at_startup();
    };
    switch_stop("update-startup-switch", switch, toggle)
}
