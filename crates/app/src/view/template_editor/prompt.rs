use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant};

use crate::state::{State, UnsavedAnswer};
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn unsaved_changes_prompt(state: &State) -> Option<El> {
    state.template_editor.asking.as_ref()?;
    let buttons = row()
        .w_full()
        .gap(space::M)
        .child(answer(
            "Discard",
            "unsaved-discard",
            ButtonVariant::Neutral,
            UnsavedAnswer::Discard,
        ))
        .child(spacer())
        .child(answer(
            "Cancel",
            "unsaved-cancel",
            ButtonVariant::Neutral,
            UnsavedAnswer::Cancel,
        ))
        .child(answer(
            "Save",
            "unsaved-save",
            ButtonVariant::Contrast,
            UnsavedAnswer::Save,
        ));
    let prompt = col()
        .key("unsaved-prompt")
        .w(size::CONFIRM_DIALOG)
        .px(space::XXL)
        .py(space::XXL)
        .gap(space::L)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(
            text("Unsaved changes")
                .font(type_::TITLE)
                .color(colors().text),
        )
        .child(
            text(state.template_editor.title())
                .w_full()
                .truncate()
                .font(type_::BODY)
                .color(colors().muted),
        )
        .child(buttons)
        .modal_tx(true, |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.answer_unsaved_prompt(UnsavedAnswer::Cancel, transaction);
        });
    let veil = el()
        .key("unsaved-scrim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(colors().scrim)
        .center()
        .child(prompt);
    Some(veil)
}

fn answer(
    label: &'static str,
    key: &'static str,
    variant: ButtonVariant,
    chosen: UnsavedAnswer,
) -> El {
    Button::new(label)
        .variant(variant)
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.answer_unsaved_prompt(chosen, transaction);
        })
        .build(kit())
        .key(key)
}
