use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant};

use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn quit_dialog(state: &State) -> El {
    let quit = Button::new("Quit")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.quit_despite_running_work(transaction);
        })
        .build(kit())
        .key("quit");
    let keep_running = Button::new("Keep running")
        .variant(ButtonVariant::Contrast)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        })
        .build(kit())
        .key("keep-running");
    col()
        .key("quit-dialog")
        .w(size::CONFIRM_DIALOG)
        .px(space::XXL)
        .py(space::XXL)
        .gap(space::XL)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(
            text(what_is_running(state))
                .font(type_::TITLE)
                .color(colors().text),
        )
        .child(
            row()
                .w_full()
                .gap(space::M)
                .child(spacer())
                .child(quit)
                .child(keep_running),
        )
}

fn what_is_running(state: &State) -> &'static str {
    match (state.ingest.is_idle(), state.batch_jobs.is_idle()) {
        (false, false) => "Ingest and operations are running",
        (true, false) => "Operations are running",
        (_, true) => "Ingest is running",
    }
}
