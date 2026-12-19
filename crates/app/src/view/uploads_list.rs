use std::borrow::Cow;

use photorig_transfer::JobId;
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use super::name_cut::cut_to;
use super::problem::details_button;
use crate::settings::NameTruncation;
use crate::state::{ProblemSource, State, UploadJobView, UploadPhase, Uploads};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

pub(super) fn uploads_list(
    uploads: &Uploads,
    panel_is_open: bool,
    file_names: NameTruncation,
) -> Option<El> {
    let list = col()
        .key("uploads-panel")
        .w_full()
        .px(space::L)
        .gap(space::S)
        .child(job_rows(uploads, file_names))
        .child(choose_destination_button());
    panel_is_open.then_some(list)
}

fn job_rows(uploads: &Uploads, file_names: NameTruncation) -> El {
    let jobs = uploads.jobs();
    match jobs.last() {
        None => text("Nothing sent yet")
            .font(type_::SECONDARY)
            .color(colors().dim),
        Some(newest) => overlay_scrolled(
            col()
                .key("upload-jobs")
                .w_full()
                .max_h(size::UPLOADS_LIST_MAX_HEIGHT)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    col()
                        .key("upload-job-rows")
                        .w_full()
                        .gap(space::S)
                        .growth(GrowthSpec::default())
                        .virtual_rows(
                            jobs.len(),
                            size::UPLOAD_JOB_ROW,
                            newest_first_key,
                            move |state: &State, position| {
                                job_row(newest_first(state, position), file_names)
                            },
                        )
                        .virtual_rows_version((jobs.len(), newest.job.0)),
                ),
        ),
    }
}

fn newest_first(state: &State, position: usize) -> &UploadJobView {
    let jobs = state.uploads.jobs();
    &jobs[jobs.len() - 1 - position]
}

fn newest_first_key(state: &State, position: usize) -> Cow<'_, str> {
    format!("job{}", newest_first(state, position).job.0).into()
}

fn job_row(job: &UploadJobView, file_names: NameTruncation) -> El {
    col()
        .key(format!("job{}", job.job.0))
        .w_full()
        .gap(space::XXS)
        .child(
            row()
                .w_full()
                .gap(space::S)
                .center_y()
                .child(
                    cut_to(text(job.file_name.clone()).grow(1.0).min_w(0.0), file_names)
                        .font(type_::SMALL)
                        .color(colors().text),
                )
                .child(job_state(job))
                .children(job_failure_details(job))
                .children(job_control(job)),
        )
        .child(job_progress(job))
}

fn job_state(job: &UploadJobView) -> El {
    let shown = match &job.phase {
        UploadPhase::Preparing => "preparing".to_owned(),
        UploadPhase::Queued => "queued".to_owned(),
        UploadPhase::Sending => format!("{}%", (job.fraction() * 100.0).round()),
        UploadPhase::Retrying(attempt) => format!("retry {attempt}"),
        UploadPhase::Succeeded => "sent".to_owned(),
        UploadPhase::Skipped => "skipped".to_owned(),
        UploadPhase::Canceled => "canceled".to_owned(),
        UploadPhase::Failed => "failed".to_owned(),
    };
    text(shown).font(type_::SMALL).color(colors().dim)
}

fn job_failure_details(job: &UploadJobView) -> Option<El> {
    let failed = job.phase == UploadPhase::Failed && job.failure.is_some();
    failed.then(|| details_button(ProblemSource::UploadJob(job.job)))
}

fn job_progress(job: &UploadJobView) -> El {
    let filled = match job.phase {
        UploadPhase::Succeeded | UploadPhase::Skipped => 1.0,
        _ => job.fraction(),
    };
    row()
        .key(format!("job{}-bar", job.job.0))
        .w_full()
        .h(size::PROGRESS)
        .radius(size::PROGRESS / 2.0)
        .fill(colors().line_strong)
        .child(el().w_frac(filled).h_full().fill(colors().text))
}

fn job_control(job: &UploadJobView) -> Option<El> {
    match job.phase {
        UploadPhase::Failed | UploadPhase::Canceled => Some(retry_button(job.job)),
        UploadPhase::Preparing
        | UploadPhase::Queued
        | UploadPhase::Sending
        | UploadPhase::Retrying(_) => Some(cancel_button(job.job)),
        UploadPhase::Succeeded | UploadPhase::Skipped => None,
    }
}

fn cancel_button(job: JobId) -> El {
    Button::new("Cancel")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.cancel_upload_job(job);
        })
        .build(kit())
        .key(format!("job{}-cancel", job.0))
}

fn retry_button(job: JobId) -> El {
    Button::new("Retry")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.retry_upload_job(job);
        })
        .build(kit())
        .key(format!("job{}-retry", job.0))
}

fn choose_destination_button() -> El {
    Button::new("Other destination…")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_upload_dialog();
        })
        .build(kit())
        .key("panel-upload")
}
