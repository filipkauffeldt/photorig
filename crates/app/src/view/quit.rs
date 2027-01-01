use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant};

use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn quit_dialog(state: &State) -> El {
    let unsaved = state.unsaved_photo_count_line();
    let quit = answer_button(
        "Quit",
        "quit",
        ButtonVariant::Neutral,
        |state, transaction| {
            state.quit_despite_running_work(transaction);
        },
    );
    let answers = match unsaved {
        Some(_) => vec![
            quit,
            answer_button(
                "Cancel",
                "cancel-quit",
                ButtonVariant::Neutral,
                |state, _| {
                    state.close_overlay();
                },
            ),
            answer_button(
                "Retry",
                "retry-saving",
                ButtonVariant::Contrast,
                |state, transaction| {
                    state.retry_unsaved_metadata_then_quit(transaction);
                },
            ),
        ],
        None => vec![
            quit,
            answer_button(
                "Keep running",
                "keep-running",
                ButtonVariant::Contrast,
                |state, _| {
                    state.close_overlay();
                },
            ),
        ],
    };
    let lines = what_is_running(state)
        .map(str::to_owned)
        .into_iter()
        .chain(unsaved);
    col()
        .key("quit-dialog")
        .w(size::CONFIRM_DIALOG)
        .px(space::XXL)
        .py(space::XXL)
        .gap(space::XL)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .children(lines.map(|line| text(line).font(type_::TITLE).color(colors().text)))
        .child(
            row()
                .w_full()
                .gap(space::M)
                .child(spacer())
                .children(answers),
        )
}

fn answer_button(
    label: &str,
    key: &str,
    variant: ButtonVariant,
    answer: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    Button::new(label)
        .variant(variant)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            answer(state, transaction);
        })
        .build(kit())
        .key(key)
}

fn what_is_running(state: &State) -> Option<&'static str> {
    let ingest = !state.ingest.is_idle();
    let operations = state.batch_jobs.would_lose_work_when_stopped();
    let uploads = state.uploads.preparations.is_preparing();
    match (ingest, operations, uploads) {
        (true, true, true) => Some("Ingest, operations and upload preparation are running"),
        (true, true, false) => Some("Ingest and operations are running"),
        (true, false, true) => Some("Ingest and upload preparation are running"),
        (false, true, true) => Some("Operations and upload preparation are running"),
        (false, true, false) => Some("Operations are running"),
        (false, false, true) => Some("Upload preparation is running"),
        (true, false, false) => Some("Ingest is running"),
        (false, false, false) => None,
    }
}
