use std::time::Instant;

use rune::{El, Tx, col, el, icon, row, spacer, text};
use rune_kit::{IconButton, IconButtonVariant, Progress};
use rune_theme_opencode::icons;

use super::problem::{details_button, problem_line};
use crate::ingest::{
    CardProgress, CardRun, IngestState, WatchedFolder, cards_in_progress, summary_of,
};
use crate::problem::Problem;
use crate::state::{ProblemSource, State};
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn card_section(ingest: &IngestState, title: El) -> Vec<El> {
    if ingest.runs.is_empty() && ingest.watched.is_empty() {
        return Vec::new();
    }
    let watched = ingest
        .watched
        .iter()
        .enumerate()
        .map(|(position, folder)| watched_row(position, folder));
    std::iter::once(title)
        .chain(card_run_rows(ingest))
        .chain(watched)
        .collect()
}

fn card_run_rows(ingest: &IngestState) -> Vec<El> {
    if ingest.runs.is_empty() {
        return Vec::new();
    }
    if ingest.cards_are_idle() {
        return vec![summary_line(ingest)];
    }
    cards_in_progress(&ingest.runs)
        .iter()
        .enumerate()
        .map(|(position, card)| card_progress(position, card))
        .collect()
}

fn watched_row(position: usize, folder: &WatchedFolder) -> El {
    let batch = folder
        .progress
        .run
        .as_ref()
        .map(|run| run.progress(Instant::now()));
    let id = folder.card.id();
    let stop = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Stop watching")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.stop_watching(id);
        })
        .build(kit())
        .key(format!("stop-watching{position}"));
    let title = row()
        .w_full()
        .h(size::CARD_CANCEL)
        .gap(space::M)
        .center_y()
        .child(icon(&icons::FOLDER, size::ICON).color(colors().muted))
        .child(
            text(folder.card.label().to_owned())
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(type_::BODY)
                .color(colors().text),
        )
        .child(stop);
    let copying = batch
        .as_ref()
        .map(|batch| progress_line(batch.done as f32 / batch.total.max(1) as f32));
    let time_left = batch.map(|batch| dim_mono(batch.time_left));
    let ingested = row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(dim_mono(folder.progress.ingested_text()))
        .child(spacer())
        .children(time_left);
    col()
        .key(format!("watched{position}"))
        .w_full()
        .px(space::L)
        .py(space::S)
        .gap(space::S)
        .child(title)
        .children(copying)
        .child(ingested)
        .children(watched_problems(folder))
}

fn watched_problems(folder: &WatchedFolder) -> Option<El> {
    let problem = text(folder.progress.problem_text()?)
        .grow(1.0)
        .min_w(0.0)
        .wrap()
        .font(type_::SMALL)
        .color(colors().text);
    let details = details_button(ProblemSource::Card(folder.card.id()));
    Some(
        row()
            .w_full()
            .gap(space::S)
            .center_y()
            .child(problem)
            .child(details),
    )
}

fn summary_line(ingest: &IngestState) -> El {
    let details = ingest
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
        .child(summary_text(&ingest.runs))
        .children(details)
        .role("button")
        .label("Clear ingest summary")
        .hover_fill(colors().raised)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.ingest.dismiss_summary();
        })
}

fn summary_text(runs: &[CardRun]) -> El {
    let summary = summary_of(runs);
    let line = |content: String, ink| text(content).wrap().font(type_::MONO).color(ink);
    let outcome = (!summary.outcome.is_empty()).then(|| line(summary.outcome, colors().muted));
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .children(outcome)
        .child(line(summary.cards, colors().dim))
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
        (false, false) => format!("read {}, write {}", card.read_speed, card.write_speed),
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
        .on_press(move |state: &mut State, transaction: &mut Tx| {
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
    Progress::new(Some(fraction))
        .color(colors().text)
        .track_color(colors().line_strong)
        .build(kit())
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
        .child(dim_mono(format!("{} of {}", card.done, card.total)))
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
