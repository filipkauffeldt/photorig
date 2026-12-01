mod cards;
mod compare;
mod footer;
mod grid;
mod header;
mod ingest;
mod mark_filters;
mod marks;
mod metadata;
mod picture;
mod quit;
mod settings;
mod shortcuts;
mod sidebar;
mod single;
mod toast;

use rune::{El, col, el, row};

use crate::state::{Overlay, State, ViewMode};
use crate::theme::{colors, size};

pub(crate) fn window(state: &State, display_scale: f32) -> El {
    let backdrop = row()
        .w_full()
        .h_full()
        .fill(colors().base)
        .py(size::INSET)
        .pr(size::INSET);
    let backdrop = match state.settings.panels.sidebar {
        true => backdrop.child(sidebar::sidebar(state)),
        false => backdrop.pl(size::INSET),
    };
    el().w_full()
        .h_full()
        .child(backdrop.child(sheet(state, display_scale)))
        .children(overlay(state))
        .children(toast::toast(state))
}

fn overlay(state: &State) -> Option<El> {
    let dialog = match state.overlay {
        Overlay::None => return None,
        Overlay::Shortcuts => shortcuts::shortcut_list(state),
        Overlay::Settings => settings::settings_dialog(state),
        Overlay::Ingest => ingest::ingest_dialog(state),
        Overlay::QuitConfirmation => quit::quit_dialog(),
    };
    let scrim = el()
        .key("scrim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(colors().scrim)
        .center()
        .child(dialog.modal(true, |state: &mut State| state.close_overlay()));
    Some(scrim)
}

fn sheet(state: &State, display_scale: f32) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line)
        .radius(size::SHEET_RADIUS)
        .child(header::sheet_header(state))
        .child(sheet_body(state, display_scale))
        .child(footer::sheet_footer(state))
}

fn sheet_body(state: &State, display_scale: f32) -> El {
    let photos = match state.view_mode {
        ViewMode::Grid => grid::thumbnail_grid(state),
        ViewMode::Single { zoomed } => single::single_view(state, zoomed, display_scale),
        ViewMode::Compare => compare::compare_view(state),
    };
    let body = row().w_full().grow(1.0).min_h(0.0).child(photos);
    if !state.settings.panels.metadata || state.focused_index().is_none() {
        return body;
    }
    body.child(el().w(size::HAIRLINE).h_full().fill(colors().line))
        .child(metadata::metadata_sidebar(state))
}
