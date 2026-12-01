mod grid;
mod marks;
mod metadata;
mod sheet;
mod sidebar;
mod single;
mod toast;

use rune::{El, col, el, row};

use crate::state::{State, ViewMode};
use crate::theme::{colors, size};

pub(crate) fn window(state: &State, display_scale: f32) -> El {
    let backdrop = row()
        .w_full()
        .h_full()
        .fill(colors().base)
        .py(size::INSET)
        .pr(size::INSET);
    let backdrop = match state.panels_visible {
        true => backdrop.child(sidebar::sidebar(state)),
        false => backdrop.pl(size::INSET),
    };
    backdrop
        .child(sheet(state, display_scale))
        .children(toast::toast(state))
}

fn sheet(state: &State, display_scale: f32) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line)
        .radius(size::SHEET_RADIUS)
        .child(sheet::sheet_header(state))
        .child(sheet_body(state, display_scale))
        .child(sheet::sheet_footer(state))
}

fn sheet_body(state: &State, display_scale: f32) -> El {
    let photos = match state.view_mode {
        ViewMode::Grid => grid::thumbnail_grid(state),
        ViewMode::Single { zoomed } => single::single_view(state, zoomed, display_scale),
    };
    let body = row().w_full().grow(1.0).min_h(0.0).child(photos);
    if !state.panels_visible {
        return body;
    }
    body.child(el().w(size::HAIRLINE).h_full().fill(colors().line))
        .child(metadata::metadata_sidebar(state))
}
