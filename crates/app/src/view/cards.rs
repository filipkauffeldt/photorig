use rune::{El, Tx, col, el, icon, row, spacer, text};
use rune_kit::{IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::problem::{details_button, problem_line};
use crate::ingest::{CardProgress, CardRun, cards_in_progress, summary_of};
use crate::problem::Problem;
use crate::state::{ProblemSource, State};
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn card_section(state: &State, title: El) -> Vec<El> {
    if state.ingest.runs.is_empty() {
        return Vec::new();
    }
    if state.ingest.is_idle() {
        return vec![title, summary_line(state)];
    }
    std::iter::once(title)
        .chain(
            cards_in_progress(state)
                .iter()
                .enumerate()
                .map(|(position, card)| card_progress(position, card)),
        )
        .collect()
}

fn summary_line(state: &State) -> El {
    let details = state
        .ingest
        .runs
        .iter()
        .any(CardRun::has_problem_details)
        .then(|| details_button(ProblemSource::IngestSummary));
    row()
        .key("ingest-summary")
        .w_full()
        .px(space::L)
        .py(space::S)
        .gap(space::S)
        .center_y()
        .radius(size::NAV_RADIUS)
        .child(
            text(summary_of(&state.ingest.runs))
                .grow(1.0)
                .shrink()
                .wrap()
                .font(type_::MONO)
                .color(colors().muted),
        )
        .children(details)
        .role("button")
        .label("Clear ingest summary")
        .hover_fill(colors().raised)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.dismiss_ingest_summary();
        })
}

fn card_progress(position: usize, card: &CardProgress) -> El {
    let hovered = card_progress_row(position, card);
    let speeds = read_and_write_speeds(card);
    match speeds.is_empty() {
        true => hovered,
        false => hovered.help(speeds),
    }
}

fn read_and_write_speeds(card: &CardProgress) -> String {
    match (card.read_speed.is_empty(), card.write_speed.is_empty()) {
        (true, _) | (_, true) => String::new(),
        (false, false) => format!("read {} · write {}", card.read_speed, card.write_speed),
    }
}

fn card_progress_row(position: usize, card: &CardProgress) -> El {
    col()
        .key(format!("run{position}"))
        .w_full()
        .px(space::L)
        .py(space::S)
        .gap(space::S)
        .child(card_title(position, card))
        .child(progress_line(card.done as f32 / card.total.max(1) as f32))
        .child(card_status(card))
        .hover_group()
}

fn card_title(position: usize, card: &CardProgress) -> El {
    row()
        .w_full()
        .h(size::CARD_CANCEL)
        .gap(space::M)
        .center_y()
        .child(icon(&icons::SERVER, size::ICON).color(colors().muted))
        .child(
            text(card.name.clone())
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(type_::BODY)
                .color(colors().text),
        )
        .child(speed_or_cancel(position, card))
}

fn speed_or_cancel(position: usize, card: &CardProgress) -> El {
    let speed = row()
        .w_full()
        .justify_end()
        .child(dim_mono(card.speed.clone()));
    let slot = el().w(size::CARD_SPEED).h(size::CARD_CANCEL);
    if !card.can_cancel {
        return slot.center().child(speed);
    }
    let id = card.card;
    let cancel = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Cancel card")
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.ingest.cancel_card(id);
        })
        .build(kit())
        .key(format!("cancel-run{position}"));
    slot.center().child(speed.group_opacity(1.0, 0.0)).child(
        row()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center_y()
            .justify_end()
            .child(cancel)
            .group_opacity(0.0, 1.0),
    )
}

pub(super) fn progress_line(fraction: f32) -> El {
    row()
        .w_full()
        .h(size::PROGRESS)
        .radius(size::PROGRESS / 2.0)
        .fill(colors().line_strong)
        .child(el().w_frac(fraction).h_full().fill(colors().text))
}

fn card_status(card: &CardProgress) -> El {
    match &card.rejection {
        Some(rejection) => rejected_status(card, rejection),
        None => copy_status(card),
    }
}

fn rejected_status(card: &CardProgress, rejection: &Problem) -> El {
    let summary = text(rejection.summary.clone())
        .font(type_::SMALL)
        .color(colors().text);
    let source = ProblemSource::Card(card.card);
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(problem_line(summary, rejection, source))
        .child(spacer())
        .child(media_label(card))
}

fn media_label(card: &CardProgress) -> El {
    text(card.media.clone())
        .font(type_::SMALL)
        .color(colors().dim)
}

fn copy_status(card: &CardProgress) -> El {
    let trailing = match card.problem.is_empty() {
        true => dim_mono(card.time_left.clone()),
        false => problem_status(card),
    };
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(dim_mono(format!("{} / {}", card.done, card.total)))
        .child(media_label(card))
        .child(spacer())
        .child(trailing)
}

fn problem_status(card: &CardProgress) -> El {
    let problem = text(card.problem.clone())
        .min_w(0.0)
        .truncate()
        .font(type_::SMALL)
        .color(colors().text);
    let details = card
        .lists_failures
        .then(|| details_button(ProblemSource::Card(card.card)));
    row()
        .shrink()
        .gap(space::S)
        .center_y()
        .child(problem)
        .children(details)
}

fn dim_mono(content: String) -> El {
    text(content).font(type_::MONO).color(colors().dim)
}
