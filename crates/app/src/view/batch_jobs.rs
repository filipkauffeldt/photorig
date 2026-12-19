use rune::{Align, El, Side, Tx, col, el, row, spacer, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Placement, Progress, popover,
};
use rune_theme_opencode::icons;

use super::marks::grouped_thousands;
use crate::state::{BatchJobId, BatchJobView, BatchJobs, JobProgress, State};
use crate::theme::{colors, kit, size, space, type_};

const PROGRESS_PILL: &str = "batch-progress";
pub(super) const BATCH_JOBS_CORNER: &str = "batch-jobs-corner";

pub(super) fn batch_progress_slot(batch_jobs: &BatchJobs) -> Option<El> {
    let primary = batch_jobs.primary()?;
    let cancel = lone_job_cancel(batch_jobs, primary);
    Some(
        row()
            .key("batch-progress-slot")
            .shrink()
            .min_w(0.0)
            .gap(space::S)
            .center_y()
            .child(progress_pill(primary, batch_jobs.extra_count()))
            .children(cancel),
    )
}

fn progress_pill(primary: &BatchJobView, extra_jobs: usize) -> El {
    let counter = counter_text(primary.progress).map(|counter| {
        text(counter)
            .key("batch-progress-counter")
            .font(type_::MONO)
            .color(colors().muted)
    });
    let extra = (extra_jobs > 0).then(|| {
        text(format!("+{extra_jobs}"))
            .key("batch-progress-extra")
            .font(type_::MONO)
            .color(colors().dim)
    });
    row()
        .key(PROGRESS_PILL)
        .shrink()
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(progress_bar(primary.progress).w(size::BATCH_BAR_WIDTH))
        .child(
            text(primary.label.clone())
                .key("batch-progress-label")
                .shrink()
                .min_w(0.0)
                .truncate()
                .font(type_::SECONDARY)
                .color(colors().text),
        )
        .children(counter)
        .children(extra)
        .role("button")
        .label(primary.label.clone())
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_batch_jobs_popover();
        })
}

fn lone_job_cancel(batch_jobs: &BatchJobs, job: &BatchJobView) -> Option<El> {
    if batch_jobs.extra_count() > 0 || !job.cancellable {
        return None;
    }
    Some(match job.cancelling {
        true => cancelling_label().key("batch-progress-cancelling"),
        false => footer_cancel_button(job.id),
    })
}

fn footer_cancel_button(id: BatchJobId) -> El {
    IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Cancel")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.cancel_batch_job(id);
        })
        .build(kit())
        .key("batch-progress-cancel")
}

fn cancelling_label() -> El {
    text("Cancelling…").font(type_::SMALL).color(colors().muted)
}

fn progress_bar(progress: JobProgress) -> El {
    Progress::new(progress.fraction())
        .height(size::BATCH_BAR_HEIGHT)
        .color(colors().text)
        .track_color(colors().line_strong)
        .build(kit())
}

fn counter_text(progress: JobProgress) -> Option<String> {
    let (done, total) = progress.counts()?;
    Some(format!(
        "{} / {}",
        grouped_thousands(done),
        grouped_thousands(total)
    ))
}

pub(super) fn batch_jobs_popover(batch_jobs: &BatchJobs) -> El {
    let surface = col()
        .key("batch-jobs-popover")
        .w(size::BATCH_JOBS_POPOVER)
        .px(space::L)
        .py(space::L)
        .gap(space::L)
        .child(popover_header(batch_jobs.active().len()))
        .children(jobs_between_hairlines(batch_jobs))
        .child(corner_the_notices_sit_beside());
    let surface = popover::raised(kit(), surface, size::SHEET_RADIUS).modal_tx(
        true,
        |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        },
    );
    popover::anchored(kit(), surface, PROGRESS_PILL, Placement::TopStart, space::S)
}

pub(super) fn beside_the_popover(notices: El) -> El {
    notices.anchored(BATCH_JOBS_CORNER, Side::Right, Align::End, space::M)
}

fn corner_the_notices_sit_beside() -> El {
    el().key(BATCH_JOBS_CORNER)
        .pin(None, None, Some(0.0), Some(0.0))
}

fn jobs_between_hairlines(batch_jobs: &BatchJobs) -> impl Iterator<Item = El> {
    batch_jobs.active().enumerate().flat_map(|(position, job)| {
        let hairline = (position > 0).then(hairline);
        hairline.into_iter().chain([job_row(job)])
    })
}

fn hairline() -> El {
    el().key("batch-job-divider")
        .w_full()
        .h(size::HAIRLINE)
        .fill(colors().line)
}

fn popover_header(job_count: usize) -> El {
    row()
        .w_full()
        .center_y()
        .child(text("Running").font(type_::SECONDARY).color(colors().muted))
        .child(spacer())
        .child(
            text(job_count.to_string())
                .key("batch-jobs-count")
                .font(type_::MONO)
                .color(colors().dim),
        )
}

fn job_row(job: &BatchJobView) -> El {
    let key = format!("batch-job-{}", job.id.number());
    let detail = job.detail.as_ref().map(|detail| {
        text(detail.clone())
            .w_full()
            .truncate()
            .font(type_::MONO)
            .color(colors().dim)
    });
    col()
        .key(key)
        .w_full()
        .gap(space::S)
        .child(job_title_line(job))
        .children(detail)
        .child(progress_bar(job.progress))
        .children(cancel_control(job))
}

fn job_title_line(job: &BatchJobView) -> El {
    let counter = counter_text(job.progress).unwrap_or_else(|| "…".to_owned());
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(
            text(job.label.clone())
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(type_::SECONDARY)
                .color(colors().text),
        )
        .child(text(counter).font(type_::MONO).color(colors().muted))
}

fn cancel_control(job: &BatchJobView) -> Option<El> {
    if !job.cancellable {
        return None;
    }
    let control = match job.cancelling {
        true => text("Cancelling…").font(type_::SMALL).color(colors().muted),
        false => cancel_button(job.id),
    };
    Some(row().w_full().justify_end().child(control))
}

fn cancel_button(id: BatchJobId) -> El {
    Button::new("Cancel")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.cancel_batch_job(id);
        })
        .build(kit())
        .key(format!("batch-job-{}-cancel", id.number()))
}
