use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant};

use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn quit_dialog() -> El {
    let quit = Button::new("Quit")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.quit_despite_ingest(transaction);
        })
        .build(kit())
        .key("quit");
    let keep_running = Button::new("Keep running")
        .variant(ButtonVariant::Contrast)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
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
            text("Ingest is running")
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
