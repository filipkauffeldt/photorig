use std::borrow::Cow;

use photorig_transfer::JobId;
use rune::{Color, El, GrowthSpec, Icon, ScrollSpec, Tx, col, el, icon, row, text};
use rune_kit::{IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::cards::progress_line;
use super::name_cut::cut_to;
use super::problem::details_button;
use super::stops::ringed;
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
        .pt(space::M)
        .gap(space::S)
        .child(
            col()
                .w_full()
                .px(space::L)
                .child(job_rows(uploads, file_names)),
        )
        .child(
            row()
                .w_full()
                .px(space::L - space::S)
                .gap(space::S)
                .children(retry_all_button(uploads))
                .child(choose_destination_button()),
        );
    panel_is_open.then_some(list)
}

fn job_rows(uploads: &Uploads, file_names: NameTruncation) -> El {
    let jobs = uploads.jobs();
    match jobs.is_empty() {
        true => text("Nothing sent yet")
            .font(type_::SECONDARY)
            .color(colors().dim),
        false => overlay_scrolled(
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
                                let job = newest_first(&state.uploads, position);
                                let lost = state.uploads.has_lost_its_file(job.job);
                                job_row(job, lost, file_names)
                            },
                        )
                        .virtual_rows_version(uploads.jobs_revision()),
                ),
        ),
    }
}

fn newest_first(uploads: &Uploads, position: usize) -> &UploadJobView {
    let jobs = uploads.jobs();
    &jobs[jobs.len() - 1 - position]
}

fn newest_first_key(state: &State, position: usize) -> Cow<'_, str> {
    format!("job{}", newest_first(&state.uploads, position).job.0).into()
}

fn job_row(job: &UploadJobView, has_lost_its_file: bool, file_names: NameTruncation) -> El {
    col()
        .key(format!("job{}", job.job.0))
        .w_full()
        .gap(space::XXS)
        .child(
            row()
                .w_full()
                .h(size::UPLOAD_JOB_ROW)
                .gap(space::S)
                .center_y()
                .child(
                    cut_to(text(job.file_name.clone()).grow(1.0).min_w(0.0), file_names)
                        .font(type_::SMALL)
                        .color(name_ink(job.phase)),
                )
                .children(job_state(job))
                .children(job_failure_details(job))
                .children(job_controls(job, has_lost_its_file)),
        )
        .children(job_explanation(job))
        .children(job_progress(job))
}

fn name_ink(phase: UploadPhase) -> Color {
    match phase {
        UploadPhase::Succeeded => colors().dim,
        _ => colors().text,
    }
}

fn job_state(job: &UploadJobView) -> Option<El> {
    let shown = match &job.phase {
        UploadPhase::Preparing => "preparing".to_owned(),
        UploadPhase::Queued => "queued".to_owned(),
        UploadPhase::Sending => format!("{}%", (job.fraction() * 100.0).round()),
        UploadPhase::Retrying(attempt) => format!("retry {attempt}"),
        // Too long to share the line with the name: `job_explanation` says it below.
        UploadPhase::Waiting => return None,
        UploadPhase::Succeeded => return Some(sent_check(job.job)),
        UploadPhase::Skipped => "skipped".to_owned(),
        UploadPhase::Canceled => "canceled".to_owned(),
        UploadPhase::Failed | UploadPhase::Unsendable => "failed".to_owned(),
    };
    let ink = match job.phase {
        UploadPhase::Failed | UploadPhase::Unsendable => colors().text,
        _ => colors().dim,
    };
    Some(text(shown).font(type_::SMALL).color(ink))
}

fn sent_check(job: JobId) -> El {
    el().key(format!("job{}-sent", job.0))
        .size(size::UPLOAD_JOB_ROW, size::UPLOAD_JOB_ROW)
        .center()
        .child(icon(&icons::CHECK_SMALL, size::ICON).color(colors().dim))
        .role("img")
        .label("Sent")
}

fn job_explanation(job: &UploadJobView) -> Option<El> {
    let heading = match job.phase {
        UploadPhase::Waiting => Some("Waiting for connection"),
        UploadPhase::Unsendable => None,
        _ => return None,
    };
    let reason = job.failure.clone()?;
    let line = |shown: String| {
        text(shown)
            .font(type_::SMALL)
            .color(colors().dim)
            .w_full()
            .wrap_anywhere()
    };
    let explanation = col()
        .w_full()
        .children(heading.map(|heading| line(heading.to_owned())))
        .child(line(reason));
    Some(explanation)
}

fn job_failure_details(job: &UploadJobView) -> Option<El> {
    let failed = job.phase == UploadPhase::Failed && job.failure.is_some();
    failed.then(|| details_button(ProblemSource::UploadJob(job.job)))
}

fn job_progress(job: &UploadJobView) -> Option<El> {
    let being_sent = matches!(job.phase, UploadPhase::Sending | UploadPhase::Retrying(_));
    being_sent.then(|| progress_line(job.fraction()).key(format!("job{}-bar", job.job.0)))
}

fn job_controls(job: &UploadJobView, has_lost_its_file: bool) -> impl Iterator<Item = El> {
    let can_be_retried = !has_lost_its_file
        && matches!(
            job.phase,
            UploadPhase::Failed | UploadPhase::Canceled | UploadPhase::Waiting
        );
    let retry = can_be_retried.then(|| retry_button(job.job));
    let cancel = (!job.phase.is_finished()).then(|| cancel_button(job.job));
    retry.into_iter().chain(cancel)
}

fn cancel_button(job: JobId) -> El {
    job_button(&icons::CLOSE_SMALL, "Cancel")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.cancel_upload_job(job);
        })
        .build(kit())
        .key(format!("job{}-cancel", job.0))
}

fn retry_button(job: JobId) -> El {
    job_button(&icons::REFRESH, "Retry")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.retry_upload_job(job);
        })
        .build(kit())
        .key(format!("job{}-retry", job.0))
}

fn job_button(glyph: &'static Icon, name: &'static str) -> IconButton {
    IconButton::new(glyph)
        .variant(IconButtonVariant::GhostMuted)
        .label(name)
        .help(name)
        .side(size::UPLOAD_JOB_ROW)
}

fn retry_all_button(uploads: &Uploads) -> Option<El> {
    let several_failed = uploads.failed_jobs().nth(1).is_some();
    several_failed.then(|| {
        quiet_text_button("Retry all")
            .on_press(|state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.retry_failed_uploads();
            })
            .key("panel-retry-all")
    })
}

fn choose_destination_button() -> El {
    quiet_text_button("Other destination…")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_upload_dialog();
        })
        .key("panel-upload")
}

fn quiet_text_button(label: &'static str) -> El {
    ringed(el())
        .h(size::UPLOAD_JOB_ROW)
        .px(space::S)
        .radius(size::CHIP_RADIUS)
        .center()
        .role("button")
        .label(label)
        .focusable(true)
        .keyboard_focus_only()
        .hover_fill(colors().hover)
        .child(text(label).font(type_::SMALL).color(colors().muted))
}
