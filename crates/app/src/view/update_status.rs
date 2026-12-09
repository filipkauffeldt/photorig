use rune::{El, TextStyle, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use super::cards::progress_line;
use super::stops::ringed;
use crate::state::{State, UpdateAction, UpdatePlace, UpdateReading, read_update_status};
use crate::theme::{colors, kit, size, space, type_};

pub(crate) fn update_reading(state: &State, place: UpdatePlace) -> Option<UpdateReading> {
    read_update_status(
        &state.updates.status,
        place,
        state.restart_waits_for_ingest(),
    )
}

pub(crate) fn update_status(state: &State, reading: &UpdateReading, place: UpdatePlace) -> El {
    let prefix = key_prefix(place);
    col()
        .w_full()
        .gap(space::M)
        .child(status_line(reading, place, prefix))
        .children(
            reading
                .percent
                .map(|percent| download_progress(percent, prefix)),
        )
        .children(action_row(state, &reading.actions, place))
}

fn key_prefix(place: UpdatePlace) -> &'static str {
    match place {
        UpdatePlace::Notice => "notice-",
        UpdatePlace::About => "about-",
    }
}

fn status_line(reading: &UpdateReading, place: UpdatePlace, prefix: &str) -> El {
    let line = text(reading.line.clone())
        .key(format!("{prefix}update-text"))
        .w_full();
    match place {
        UpdatePlace::Notice => line
            .font(notice_title_font())
            .color(kit().c.text_base)
            .wrap(),
        UpdatePlace::About => line
            .font(type_::SECONDARY)
            .color(about_line_color(reading))
            .truncate()
            .help(reading.line.clone()),
    }
}

fn notice_title_font() -> TextStyle {
    TextStyle {
        line_height: size::TOAST_TITLE_LINE,
        ..kit().ty.ui_medium
    }
}

fn about_line_color(reading: &UpdateReading) -> rune::Color {
    match reading.is_failure {
        true => colors().text,
        false => colors().muted,
    }
}

fn download_progress(percent: u8, prefix: &str) -> El {
    row()
        .key(format!("{prefix}update-progress"))
        .w_full()
        .gap(space::M)
        .center_y()
        .child(
            el().grow(1.0)
                .child(progress_line(f32::from(percent) / 100.0)),
        )
        .child(
            text(format!("{percent}%"))
                .key(format!("{prefix}update-percent"))
                .font(type_::MONO)
                .color(colors().dim),
        )
}

fn action_row(state: &State, actions: &[UpdateAction], place: UpdatePlace) -> Option<El> {
    if actions.is_empty() {
        return None;
    }
    let buttons = actions
        .iter()
        .map(|&action| action_button(state, action, place));
    Some(row().gap(space::M).flex_wrap().children(buttons))
}

fn action_button(state: &State, action: UpdateAction, place: UpdatePlace) -> El {
    let (label, key, is_primary) = describe(action);
    let variant = match is_primary {
        true => ButtonVariant::Neutral,
        false => ButtonVariant::Ghost,
    };
    let button = Button::new(label)
        .variant(variant)
        .control_size(button_size(place))
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            take_update_action(state, action);
        })
        .build(kit());
    let button = ringed(button).key(format!("{}{key}", key_prefix(place)));
    let waits = action == UpdateAction::RestartToUpdate && state.restart_waits_for_ingest();
    match waits {
        true => button.inert().opacity(size::DISABLED),
        false => button,
    }
}

fn button_size(place: UpdatePlace) -> ControlSize {
    match place {
        UpdatePlace::Notice => ControlSize::Small,
        UpdatePlace::About => ControlSize::Regular,
    }
}

fn describe(action: UpdateAction) -> (&'static str, &'static str, bool) {
    match action {
        UpdateAction::Update => ("Update", "update-start", true),
        UpdateAction::TryAgain => ("Try again", "update-try-again", true),
        UpdateAction::RestartToUpdate => ("Restart to update", "update-restart", true),
        UpdateAction::WhatsNew => ("What's new", "update-notes", false),
        UpdateAction::Later => ("Later", "update-later", false),
    }
}

fn take_update_action(state: &mut State, action: UpdateAction) {
    match action {
        UpdateAction::Update | UpdateAction::TryAgain => state.download_offered_update(),
        UpdateAction::RestartToUpdate => state.restart_to_update(),
        UpdateAction::WhatsNew => state.open_release_notes(),
        UpdateAction::Later => state.put_off_the_update_notice(),
    }
}
