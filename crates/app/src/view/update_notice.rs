use rune::{Edge, El, Spring, Transition, col};

use super::update_status::{update_reading, update_status};
use crate::state::{Overlay, SettingsTab, State, UpdatePlace};
use crate::theme::{kit, size};

pub(super) fn update_notice(state: &State) -> Option<El> {
    if !shows_the_update_notice(state) {
        return None;
    }
    let reading = update_reading(state, UpdatePlace::Notice)?;
    let notice = col()
        .key("update-notice")
        .role("status")
        .label(reading.line.clone())
        .w(size::TOAST)
        .padding(size::TOAST_PADDING)
        .radius(size::TOAST_RADIUS)
        .fill(kit().c.layer_01)
        .child(update_status(state, &reading, UpdatePlace::Notice));
    let raised = kit().elevate(notice, &kit().elevation.floating);
    Some(
        raised
            .transition(Transition::move_edge(Edge::Bottom))
            .motion(Spring::new(size::TOAST_SPRING.0, size::TOAST_SPRING.1)),
    )
}

fn shows_the_update_notice(state: &State) -> bool {
    let says_it_already = match &state.overlay {
        Overlay::Settings => state.settings_window.tab == SettingsTab::About,
        Overlay::ReleaseNotes => true,
        _ => false,
    };
    state.updates.notice_shown && !says_it_already
}
