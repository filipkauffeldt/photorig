use cull_transfer::JobId;
use rune::{El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::state::{State, UploadJobView, UploadPhase};
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn uploads_list(state: &State) -> Option<El> {
    let list = col()
        .key("uploads-panel")
        .w_full()
        .px(space::L)
        .gap(space::S)
        .child(job_rows(state))
        .child(choose_destination_button());
    state.uploads_panel_open.then_some(list)
}

fn job_rows(state: &State) -> El {
    let jobs = state.uploads.jobs();
    match jobs.is_empty() {
        true => text("Nothing sent yet")
            .font(type_::SECONDARY)
            .color(colors().dim),
        false => col()
            .key("upload-jobs")
            .w_full()
            .max_h(size::UPLOADS_LIST_MAX_HEIGHT)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .gap(space::S)
            .children(jobs.iter().rev().map(job_row)),
    }
}

fn job_row(job: &UploadJobView) -> El {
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
                    text(job.file_name.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate()
                        .font(type_::SMALL)
                        .color(colors().text),
                )
                .child(job_state(job))
                .children(job_control(job)),
        )
        .children(job_failure_reason(job))
        .child(job_progress(job))
}

fn job_state(job: &UploadJobView) -> El {
    let shown = match &job.phase {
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

fn job_failure_reason(job: &UploadJobView) -> Option<El> {
    if job.phase != UploadPhase::Failed {
        return None;
    }
    let reason = job.failure.clone()?;
    Some(
        text(reason)
            .key(format!("job{}-failure", job.job.0))
            .w_full()
            .wrap_anywhere()
            .font(type_::SMALL)
            .color(colors().dim),
    )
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
        UploadPhase::Queued | UploadPhase::Sending | UploadPhase::Retrying(_) => {
            Some(cancel_button(job.job))
        }
        UploadPhase::Succeeded | UploadPhase::Skipped => None,
    }
}

fn cancel_button(job: JobId) -> El {
    Button::new("Cancel")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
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
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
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
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_upload_dialog();
        })
        .build(kit())
        .key("panel-upload")
}
