use rune::{El, ScrollSpec, TextStyle, Tx, col, el, icon, row, text};
use rune_kit::{Placement, popover};

use super::glyphs;
use crate::problem::Problem;
use crate::state::{ProblemSource, State};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

pub(super) fn problem_line(summary: El, problem: &Problem, source: ProblemSource) -> El {
    let button = problem.detail.is_some().then(|| details_button(source));
    row()
        .shrink()
        .gap(space::S)
        .center_y()
        .child(summary.shrink().truncate())
        .children(button)
}

pub(super) fn details_button(source: ProblemSource) -> El {
    el().key(source.button_key())
        .size(size::DETAILS_BUTTON, size::DETAILS_BUTTON)
        .radius(size::CHIP_RADIUS)
        .center()
        .child(icon(&glyphs::INFO, size::DETAILS_ICON).color(colors().muted))
        .role("button")
        .label("Details")
        .hover_fill(colors().hover)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.notices.show_problem_details(source);
        })
}

pub(super) fn problem_details_layer(state: &State) -> Option<El> {
    let (source, detail) = state.shown_problem_details()?;
    let message = text(detail)
        .key("problem-details-text")
        .w_full()
        .wrap_anywhere()
        .selectable(true)
        .font(detail_font(source))
        .color(colors().text);
    let surface = col()
        .key("problem-details")
        .w(size::PROBLEM_DETAILS)
        .max_h(size::PROBLEM_DETAILS_HEIGHT)
        .px(space::L)
        .py(space::L)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(message);
    let surface = overlay_scrolled(surface);
    let surface = popover::raised(kit(), surface, size::NAV_RADIUS).modal_tx(
        true,
        |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.notices.close_problem_details();
        },
    );
    Some(popover::anchored(
        kit(),
        surface,
        &source.button_key(),
        Placement::BottomStart,
        space::XS,
    ))
}

fn detail_font(source: ProblemSource) -> TextStyle {
    match source {
        ProblemSource::CaptionStartRule(_) => type_::MONO,
        _ => type_::BODY,
    }
}
