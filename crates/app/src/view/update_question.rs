use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant};

use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};

const QUESTION: &str = "Check for updates at startup?";
const EXPLANATION: &str = "PhotoRig asks GitHub once at startup whether a newer version exists. \
                           Nothing about you or your photos is sent.";

pub(super) fn update_question() -> El {
    col()
        .key("update-question")
        .w(size::UPDATE_QUESTION)
        .px(space::XXL)
        .py(space::XXL)
        .gap(space::XL)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(question_focused_first())
        .child(
            row()
                .w_full()
                .gap(space::M)
                .child(spacer())
                .child(answer_button("Don't check", "dont-check-updates", false))
                .child(answer_button(
                    "Check at startup (recommended)",
                    "check-updates-at-startup",
                    true,
                )),
        )
}

fn question_focused_first() -> El {
    col()
        .key("update-question-text")
        .w_full()
        .gap(space::XL)
        .focusable(true)
        .autofocus()
        .no_focus_ring()
        .child(text(QUESTION).font(type_::TITLE).color(colors().text))
        .child(
            text(EXPLANATION)
                .w_full()
                .font(type_::BODY)
                .color(colors().muted)
                .wrap(),
        )
}

fn answer_button(label: &str, key: &str, checks_at_startup: bool) -> El {
    Button::new(label)
        .variant(ButtonVariant::Neutral)
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.answer_update_question(checks_at_startup);
        })
        .build(kit())
        .key(key)
}
