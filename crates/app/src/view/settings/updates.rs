use photorig_update::DevSource;
use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Select, SelectAppearance, SelectOption, Switch};

use crate::dev_builds::{is_newer, name_of, short_commit};
use crate::settings::Settings;
use crate::state::{DevChoice, State, UpdatePlace, UpdateStatus, Updates};
use crate::theme::{colors, field_select_kit, kit, size, space, type_};
use crate::view::stops::switch_stop;
use crate::view::update_status::{update_reading, update_status};

pub(crate) const UPDATE_CONTROLS: &str = "update-controls";
const DEVELOPMENT_BUILD: &str = "Development build";

pub(super) fn update_controls(state: &State, popups: &mut Vec<El>) -> El {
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
            .children(
                (state.updates.dev.as_ref())
                    .map(|dev| build_choice_row(dev, &state.updates.status, popups)),
            )
            .children(shared_update_status(state)),
    }
}

fn shared_update_status(state: &State) -> Option<El> {
    let reading = update_reading(state, UpdatePlace::About)?;
    Some(update_status(state, &reading, UpdatePlace::About))
}

/// Which build runs, such as `#284 Copy a crop · 5aa8edb · 23 Dec 14:05`.
pub(super) fn build_line(dev: &DevChoice) -> String {
    let name = name_of(dev.running.source, dev.list.as_deref());
    let commit = short_commit(&dev.running.commit);
    let built = i64::try_from(dev.running.built)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .map(|time| time.with_timezone(&chrono::Local).format(" · %-d %b %H:%M"));
    match built {
        Some(built) => format!("{name} · {commit}{built}"),
        None => format!("{name} · {commit}"),
    }
}

fn build_choice_row(dev: &DevChoice, status: &UpdateStatus, popups: &mut Vec<El>) -> El {
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(text("Build").font(type_::BODY).color(colors().muted))
        .child(build_picker(dev, popups).grow(1.0).min_w(0.0))
        .children(switch_button(dev, status))
}

fn build_picker(dev: &DevChoice, popups: &mut Vec<El>) -> El {
    let options = build_options(dev);
    let picked = dev.picked.to_string();
    let open = dev.picker_is_open;
    Select::options("dev-build", options)
        .current(Some(picked.as_str()))
        .label("Build".to_owned())
        .appearance(SelectAppearance::Field)
        .fill()
        .open(open)
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.updates.open_build_picker(!open);
        })
        .on_close_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.updates.open_build_picker(false);
        })
        .on_choose(|state: &mut State, chosen, transaction: &mut Tx| {
            transaction.instant();
            state.updates.open_build_picker(false);
            if let Some(source) = DevSource::parse(chosen) {
                state.updates.pick_build(source);
            }
        })
        .build(field_select_kit(), popups)
        .h(size::FIELD)
        .radius(size::FIELD_RADIUS)
        .pl(space::M)
}

// Main, then the open pull requests, newest first. One without a build here can't be picked.
fn build_options(dev: &DevChoice) -> Vec<SelectOption> {
    let list = dev.list.as_deref();
    let numbers = list.into_iter().flat_map(|list| {
        let mut numbers: Vec<u32> = list.pull_requests.iter().map(|pull| pull.number).collect();
        numbers.sort_unstable_by(|left, right| right.cmp(left));
        numbers
    });
    let listed = std::iter::once(DevSource::Main).chain(numbers.map(DevSource::PullRequest));
    let running = dev.running.source;
    let unlisted = (list.is_none() && running != DevSource::Main).then_some(running);
    listed
        .chain(unlisted)
        .map(|source| {
            let can_be_picked =
                source == running || list.is_some_and(|list| list.build_of(source).is_some());
            SelectOption::new(source.to_string(), name_of(source, list)).disabled(!can_be_picked)
        })
        .collect()
}

// Not shown while the status below has its own button for the same build.
fn switch_button(dev: &DevChoice, status: &UpdateStatus) -> Option<El> {
    let list = dev.list.as_deref()?;
    if let UpdateStatus::ReadyToRestart(offer) | UpdateStatus::Failed { offer, .. } = status
        && offer.name == name_of(dev.picked, Some(list))
    {
        return None;
    }
    let build = list.build_of(dev.picked)?;
    let label = match dev.picked == dev.running.source {
        true => is_newer(build, &dev.running).then_some("Update")?,
        false => "Switch",
    };
    let button = Button::new(label)
        .variant(ButtonVariant::Neutral)
        .disabled(status.is_busy())
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.updates.switch_to_picked_build();
        })
        .build(kit());
    Some(button.key("switch-build"))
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
