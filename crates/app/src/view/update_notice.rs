use rune::El;
use rune_kit::Toast;

use super::update_status::{update_reading, update_status};
use crate::state::{Overlay, OverlayStack, SettingsTab, State, UpdatePlace, Updates};
use crate::theme::kit;

pub(super) fn update_notice(state: &State) -> Option<El> {
    if !shows_the_update_notice(&state.overlay, &state.updates) {
        return None;
    }
    let reading = update_reading(state, UpdatePlace::Notice)?;
    let body = update_status(state, &reading, UpdatePlace::Notice);
    Some(
        Toast::custom("update-notice", body)
            .build(kit())
            .label(reading.line),
    )
}

fn shows_the_update_notice(overlay: &OverlayStack, updates: &Updates) -> bool {
    let says_it_already = match &overlay.top {
        Overlay::Settings(window) => window.tab == SettingsTab::About,
        Overlay::ReleaseNotes => true,
        _ => false,
    };
    updates.notice_shown && !says_it_already
}
