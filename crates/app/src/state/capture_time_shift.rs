use std::collections::HashSet;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use photorig_core::{ImageId, ImageRecord};
use photorig_meta::{
    CaptureTimeShift, MetaError, StoredCaptureDates, redo_capture_time_shift, shift_capture_time,
    undo_capture_time_shift,
};
use rune::{TextEdit, Tx, Waker};

use super::photo_holds::PhotoHolds;
use super::{BatchJobHandle, HoldingWork, JobProgress, Overlay, Photos, State};
use crate::inbox::{Inbox, Post};
use crate::library;
use crate::metadata::{OutsideStep, SaveFence, in_camera_rating_for_a_new_sidecar};
use crate::problem::Problem;
use crate::view_text::counted;
use crate::work_gate::WorkGate;

pub(super) const SHIFT_RUNNING_NOTICE: &str = "A capture time shift is still running";
const SHIFT_JOB_LABEL: &str = "Shifting capture time";
const SHIFT_CANCELLED_NOTICE: &str = "Time shift cancelled";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShiftedFile {
    Primary,
    Companion,
}

#[derive(Debug, Clone)]
struct ShiftedPhoto {
    photo: ImageId,
    path: PathBuf,
    before: NaiveDateTime,
    after: NaiveDateTime,
    files: Vec<(ShiftedFile, CaptureTimeShift)>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CaptureTimeStep {
    photos: Vec<ShiftedPhoto>,
}

impl CaptureTimeStep {
    fn add(&mut self, photo: &ShiftedPhoto, files: Vec<(ShiftedFile, CaptureTimeShift)>) {
        if !files.is_empty() {
            self.photos.push(ShiftedPhoto {
                files,
                ..photo.clone()
            });
        }
    }
}

#[derive(Default)]
struct Rewrite {
    written: CaptureTimeStep,
    unwritten: CaptureTimeStep,
    failures: Vec<ShiftError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Forward,
    Backward,
}

#[derive(Debug, thiserror::Error)]
enum ShiftError {
    #[error("could not shift {}", path.display())]
    File { path: PathBuf, source: MetaError },
    #[error("the work stopped unexpectedly")]
    StoppedUnexpectedly,
}

struct ShiftRequest {
    targets: Vec<ImageRecord>,
    offset: i64,
    saves_flushed: SaveFence,
}

enum ShiftEvent {
    Shifted(ShiftedPhoto),
    Failed(ShiftError),
    Finished {
        stopped_early: bool,
        job: BatchJobHandle,
    },
}

#[derive(Default)]
struct ShiftRun {
    shifted_count: usize,
    still_listed: Vec<ShiftedPhoto>,
    failures: Vec<ShiftError>,
}

#[derive(Default)]
pub(crate) struct CaptureTimeShifts {
    events: Inbox<ShiftEvent>,
    run: Option<ShiftRun>,
    gate: WorkGate,
}

impl CaptureTimeShifts {
    pub(crate) fn wake_through(&self, waker: Waker) {
        self.events.wake_through(waker);
    }

    #[cfg(test)]
    pub(crate) fn hold_the_worker(&self) {
        self.gate.hold();
    }

    #[cfg(test)]
    pub(crate) fn release_the_worker(&self) {
        self.gate.release();
    }

    #[cfg(test)]
    pub(crate) fn release_the_worker_into_a_panic(&self) {
        self.gate.release_into_a_panic();
    }
}

impl State {
    pub(crate) fn open_shift_time(&mut self) -> bool {
        if self.browsing.action_targets().is_empty() {
            return false;
        }
        if self.holds.is_shifting_capture_times() {
            self.notices.show_notice(SHIFT_RUNNING_NOTICE.into());
            return true;
        }
        self.commit_open_field();
        self.overlay.top = Overlay::ShiftTime(Box::default());
        true
    }

    pub(crate) fn set_shift_direction(&mut self, backwards: bool) {
        if let Overlay::ShiftTime(window) = &mut self.overlay.top {
            window.backwards = backwards;
        }
    }

    pub(crate) fn shift_hours_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay.top {
            Overlay::ShiftTime(window) => Some(&mut window.hours),
            _ => None,
        }
    }

    pub(crate) fn shift_minutes_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay.top {
            Overlay::ShiftTime(window) => Some(&mut window.minutes),
            _ => None,
        }
    }

    pub(crate) fn shift_seconds_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay.top {
            Overlay::ShiftTime(window) => Some(&mut window.seconds),
            _ => None,
        }
    }

    pub(crate) fn shifted_time_preview(
        &self,
        offset: i64,
    ) -> Option<(NaiveDateTime, NaiveDateTime)> {
        let record = self.photos.record(self.browsing.cursor())?;
        let before = record.capture_time?;
        let after = before
            .checked_add_signed(chrono::TimeDelta::seconds(offset))
            .filter(|&after| after != before)?;
        Some((before, after))
    }

    pub(crate) fn shift_target_count(&self) -> usize {
        self.browsing
            .action_targets()
            .into_iter()
            .filter(|&index| self.photos.record(index).is_some_and(has_a_clock_time))
            .count()
    }

    pub(crate) fn apply_shift_capture_time(&mut self, _transaction: &mut Tx) -> bool {
        let Overlay::ShiftTime(window) = &self.overlay.top else {
            return false;
        };
        let offset = window.offset_seconds();
        let targets = self.shiftable_selection();
        if offset == 0 || targets.is_empty() || self.refuse_while_photos_are_held() {
            return false;
        }
        self.metadata.retry_unsaved();
        self.close_overlay();
        self.start_shifting_in_background(targets, offset)
    }

    fn start_shifting_in_background(&mut self, targets: Vec<ImageRecord>, offset: i64) -> bool {
        let progress = JobProgress::Determinate {
            done: 0,
            total: targets.len(),
        };
        let job = self.batch_jobs.start(SHIFT_JOB_LABEL, progress, true);
        self.capture_time_shifts.run = Some(ShiftRun::default());
        let shifted_files = (targets.iter())
            .flat_map(|record| [Some(record.path.clone()), record.companion.clone()])
            .flatten()
            .collect();
        self.hold_photos(HoldingWork::CaptureTimeShift, job.id(), shifted_files);
        let request = ShiftRequest {
            targets,
            offset,
            saves_flushed: self.metadata.fence_saves(),
        };
        let events = self.capture_time_shifts.events.post();
        let gate = self.capture_time_shifts.gate.clone();
        let spawned = std::thread::Builder::new()
            .name("capture-time-shift".into())
            .spawn(move || run_shift(request, &events, job, &gate));
        if let Err(failure) = spawned {
            self.capture_time_shifts.run = None;
            self.release_photos(&[], Vec::new());
            self.notices.show_failure(Problem::new(
                "Cannot shift capture time",
                format!("cannot start the shift: {failure}"),
            ));
            return false;
        }
        true
    }

    pub(crate) fn apply_capture_time_shift_events(&mut self, transaction: &mut Tx) -> bool {
        let events = self.capture_time_shifts.events.take();
        let changed = !events.is_empty();
        for event in events {
            match event {
                ShiftEvent::Shifted(photo) => self.adopt_shifted_photo(photo),
                ShiftEvent::Failed(failure) => self.note_shift_failure(failure),
                ShiftEvent::Finished { stopped_early, job } => {
                    self.finish_shift(stopped_early, transaction);
                    job.finish();
                    self.resume_what_waited_for_the_photos(transaction);
                }
            }
        }
        changed
    }

    fn adopt_shifted_photo(&mut self, photo: ShiftedPhoto) {
        let still_listed = is_still_listed(&self.photos, &photo);
        if still_listed {
            self.show_shifted_time(&photo, Direction::Forward);
        }
        let Some(run) = &mut self.capture_time_shifts.run else {
            return;
        };
        run.shifted_count += 1;
        if still_listed {
            run.still_listed.push(photo);
        }
    }

    fn note_shift_failure(&mut self, failure: ShiftError) {
        // Files may have been written that were never reported.
        if matches!(failure, ShiftError::StoppedUnexpectedly) {
            self.holds.postpone_the_refresh();
        }
        if let Some(run) = &mut self.capture_time_shifts.run {
            run.failures.push(failure);
        }
    }

    fn finish_shift(&mut self, stopped_early: bool, transaction: &mut Tx) {
        self.metadata.show_held_changes_again();
        self.release_photos(&[], Vec::new());
        let Some(mut run) = self.capture_time_shifts.run.take() else {
            return;
        };
        run.still_listed
            .retain(|photo| is_still_listed(&self.photos, photo));
        let has_undo = !run.still_listed.is_empty();
        if has_undo {
            self.reorder_after_capture_time_change(transaction);
            let step = CaptureTimeStep {
                photos: run.still_listed,
            };
            self.remember_capture_time_step(step);
        }
        self.show_shift_summary(run.shifted_count, stopped_early, has_undo);
        self.report_shift_failures(run.failures);
    }

    fn show_shift_summary(&mut self, shifted_count: usize, stopped_early: bool, has_undo: bool) {
        let noun = self.photos.counts().noun();
        let message = match (shifted_count, stopped_early) {
            (0, true) => SHIFT_CANCELLED_NOTICE.to_owned(),
            (0, false) => return,
            (count, true) => format!("Time shift stopped after {}", counted(count, noun)),
            (count, false) => format!("Shifted {}", counted(count, noun)),
        };
        match has_undo {
            true => self.notices.show_capture_time_undo_toast(message),
            false => self.notices.show_notice(message),
        }
    }

    fn remember_capture_time_step(&mut self, step: CaptureTimeStep) {
        self.file_history.remember_capture_time_shift(step);
        self.metadata.record_outside(OutsideStep::CaptureTimeShift);
    }

    pub(crate) fn undo_capture_time_shift(&mut self, transaction: &mut Tx) -> bool {
        if self.refuse_while_photos_are_held() {
            return false;
        }
        let Some(step) = self.file_history.take_latest_capture_time_shift() else {
            return false;
        };
        let Rewrite {
            written,
            unwritten,
            failures,
        } = self.rewrite_capture_times(&step, Direction::Backward, transaction);
        let step_kind = OutsideStep::CaptureTimeShift;
        match (written.photos.is_empty(), unwritten.photos.is_empty()) {
            (false, true) => self.metadata.note_outside_undone(step_kind),
            (false, false) => self.metadata.note_outside_partly_undone(step_kind),
            (true, true) => self.metadata.forget_latest_outside(step_kind),
            (true, false) => {}
        }
        if !written.photos.is_empty() {
            self.file_history.note_capture_time_shift_undone(written);
            self.notices.dismiss_undo_toast();
        }
        if !unwritten.photos.is_empty() {
            self.file_history.note_capture_time_shift_redone(unwritten);
        }
        self.report_shift_failures(failures);
        true
    }

    pub(super) fn redo_capture_time_shift(&mut self, transaction: &mut Tx) -> bool {
        if self.refuse_while_photos_are_held() {
            return false;
        }
        let Some(step) = self.file_history.take_redone_capture_time_shift() else {
            return false;
        };
        let Rewrite {
            written,
            unwritten,
            failures,
        } = self.rewrite_capture_times(&step, Direction::Forward, transaction);
        let step_kind = OutsideStep::CaptureTimeShift;
        match (written.photos.is_empty(), unwritten.photos.is_empty()) {
            (false, true) => self.metadata.note_outside_redone(step_kind),
            (false, false) => self.metadata.note_outside_partly_redone(step_kind),
            (true, true) => self.metadata.forget_next_outside_redo(step_kind),
            (true, false) => {}
        }
        if !written.photos.is_empty() {
            self.file_history.note_capture_time_shift_redone(written);
        }
        if !unwritten.photos.is_empty() {
            self.file_history.note_capture_time_shift_undone(unwritten);
        }
        self.report_shift_failures(failures);
        true
    }

    fn rewrite_capture_times(
        &mut self,
        step: &CaptureTimeStep,
        direction: Direction,
        transaction: &mut Tx,
    ) -> Rewrite {
        self.metadata.retry_unsaved();
        self.metadata.wait_for_saves();
        let rewrite = rewrite_files_of(&self.photos, step, direction);
        self.adopt_capture_times(&rewrite, direction, transaction);
        rewrite
    }

    fn shiftable_selection(&self) -> Vec<ImageRecord> {
        self.browsing
            .action_targets()
            .into_iter()
            .filter_map(|index| self.photos.record(index))
            .filter(|record| has_a_clock_time(record))
            .cloned()
            .collect()
    }

    // The time on screen is the primary file's, so it stays where that file was not written.
    fn adopt_capture_times(
        &mut self,
        rewrite: &Rewrite,
        direction: Direction,
        transaction: &mut Tx,
    ) {
        let primary_unwritten: HashSet<ImageId> = (rewrite.unwritten.photos.iter())
            .filter(|photo| has_the_primary_file(photo))
            .map(|photo| photo.photo)
            .collect();
        for photo in &rewrite.written.photos {
            if !primary_unwritten.contains(&photo.photo) {
                self.show_shifted_time(photo, direction);
            }
        }
        self.reorder_after_capture_time_change(transaction);
    }

    fn show_shifted_time(&mut self, photo: &ShiftedPhoto, direction: Direction) {
        let shown = match direction {
            Direction::Forward => photo.after,
            Direction::Backward => photo.before,
        };
        self.photos.show_capture_time_of(photo.photo, shown);
        if let Some(date_created) = date_created_after(photo, direction, ShiftedFile::Primary) {
            let of_companion = date_created_after(photo, direction, ShiftedFile::Companion);
            self.metadata
                .adopt_date_created(photo.photo, date_created, of_companion);
        }
    }

    fn reorder_after_capture_time_change(&mut self, transaction: &mut Tx) {
        if self.settings.general.sort == crate::settings::SortOrder::CaptureTime {
            self.refresh_order(transaction);
        }
        self.refresh_inspector();
    }

    fn report_shift_failures(&mut self, failures: Vec<ShiftError>) {
        for failure in failures {
            self.notices
                .report_problem("Cannot shift capture time", &failure);
        }
    }
}

impl PhotoHolds {
    fn is_shifting_capture_times(&self) -> bool {
        self.work() == Some(HoldingWork::CaptureTimeShift)
    }
}

fn is_still_listed(photos: &Photos, shifted: &ShiftedPhoto) -> bool {
    photos
        .record_of(shifted.photo)
        .is_some_and(|record| record.path == shifted.path)
}

fn run_shift(
    request: ShiftRequest,
    events: &Post<ShiftEvent>,
    job: BatchJobHandle,
    gate: &WorkGate,
) {
    let ShiftRequest {
        targets,
        offset,
        saves_flushed,
    } = request;
    saves_flushed.wait();
    let shifting = catch_unwind(AssertUnwindSafe(|| {
        shift_each_photo(
            &targets,
            offset,
            |position, record| announce_photo_unless_cancelled(&job, gate, position, record),
            |event| events.send(event),
        )
    }));
    let stopped_early = shifting.unwrap_or_else(|_| {
        events.send(ShiftEvent::Failed(ShiftError::StoppedUnexpectedly));
        false
    });
    events.send(ShiftEvent::Finished { stopped_early, job });
}

fn announce_photo_unless_cancelled(
    job: &BatchJobHandle,
    gate: &WorkGate,
    position: usize,
    record: &ImageRecord,
) -> ControlFlow<()> {
    gate.wait_while_held();
    if job.is_cancelled() {
        return ControlFlow::Break(());
    }
    job.advance(position, Some(library::file_name(&record.path)));
    ControlFlow::Continue(())
}

fn shift_each_photo(
    targets: &[ImageRecord],
    offset: i64,
    mut before_each_photo: impl FnMut(usize, &ImageRecord) -> ControlFlow<()>,
    mut report: impl FnMut(ShiftEvent),
) -> bool {
    for (position, record) in targets.iter().enumerate() {
        if before_each_photo(position, record).is_break() {
            return true;
        }
        let (shifted, problems) = shift_files_of(record, offset);
        if let Some(photo) = shifted {
            report(ShiftEvent::Shifted(photo));
        }
        for problem in problems {
            report(ShiftEvent::Failed(problem));
        }
    }
    false
}

fn shift_files_of(record: &ImageRecord, offset: i64) -> (Option<ShiftedPhoto>, Vec<ShiftError>) {
    let before = record
        .capture_time
        .expect("a shift target has a clock time");
    let files = [
        Some((ShiftedFile::Primary, record.path.clone())),
        record
            .companion_with_own_metadata()
            .map(|path| (ShiftedFile::Companion, path.to_owned())),
    ];
    let mut shifts = Vec::new();
    let mut failures = Vec::new();
    for (file, path) in files.into_iter().flatten() {
        // The camera's rating shows only while there is no sidecar, and the shift creates one.
        let in_camera_rating = in_camera_rating_for_a_new_sidecar(&path);
        match shift_capture_time(&path, before, offset) {
            Ok(Some(mut shift)) => {
                if let Some(rating) = in_camera_rating
                    && let Err(source) = shift.rate_the_new_sidecar(&path, rating)
                {
                    failures.push(ShiftError::File {
                        path: path.clone(),
                        source,
                    });
                }
                shifts.push((file, shift));
            }
            Ok(None) => {}
            Err(source) => failures.push(ShiftError::File { path, source }),
        }
    }
    let after = shifts.first().map(|(_, shift)| shift.after);
    let shifted = after.map(|after| ShiftedPhoto {
        photo: record.id,
        path: record.path.clone(),
        before,
        after,
        files: shifts,
    });
    (shifted, failures)
}

fn date_created_after(
    photo: &ShiftedPhoto,
    direction: Direction,
    wanted: ShiftedFile,
) -> Option<Option<String>> {
    let (_, shift) = photo.files.iter().find(|(file, _)| *file == wanted)?;
    Some(match direction {
        Direction::Forward => StoredCaptureDates::at(shift.after).photoshop_date_created,
        Direction::Backward => shift.previous_dates.photoshop_date_created.clone(),
    })
}

fn has_a_clock_time(record: &ImageRecord) -> bool {
    record.capture_time.is_some()
}

fn rewrite_files_of(photos: &Photos, step: &CaptureTimeStep, direction: Direction) -> Rewrite {
    let mut rewrite = Rewrite::default();
    for photo in &step.photos {
        let mut written = Vec::new();
        let mut unwritten = Vec::new();
        for (file, shift) in &photo.files {
            let Some(path) = file_still_there(photos, photo.photo, *file) else {
                continue;
            };
            let outcome = match direction {
                Direction::Forward => redo_capture_time_shift(&path, shift),
                Direction::Backward => undo_capture_time_shift(&path, shift),
            };
            match outcome {
                Ok(()) => written.push((*file, shift.clone())),
                Err(source) => {
                    unwritten.push((*file, shift.clone()));
                    rewrite.failures.push(ShiftError::File { path, source });
                }
            }
        }
        rewrite.written.add(photo, written);
        rewrite.unwritten.add(photo, unwritten);
    }
    rewrite
}

// A photo deleted since has nothing left to rewrite, and would otherwise fail on every undo.
fn file_still_there(photos: &Photos, photo: ImageId, file: ShiftedFile) -> Option<PathBuf> {
    let path = path_of(photos.record_of(photo)?, file)?;
    let was_deleted = photos.is_withdrawn(photo) && !path.exists();
    (!was_deleted).then_some(path)
}

fn has_the_primary_file(photo: &ShiftedPhoto) -> bool {
    (photo.files.iter()).any(|(file, _)| *file == ShiftedFile::Primary)
}

fn path_of(record: &ImageRecord, file: ShiftedFile) -> Option<PathBuf> {
    match file {
        ShiftedFile::Primary => Some(record.path.clone()),
        ShiftedFile::Companion => record.companion_with_own_metadata().map(Path::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use chrono::NaiveDateTime;
    use photorig_core::Action;
    use photorig_meta::{read_photo_metadata, sidecar_capture_time};
    use photorig_preview::{RgbaImage, encode_jpeg};
    use rune::{Mods, Tx};

    use super::*;
    use crate::library::{self, Item};
    use crate::loader::Loader;
    use crate::metadata::{EditedPhotos, SidecarStore};
    use crate::state::{BatchJobs, Folder, Keys, ShiftWindow};

    const FIRST_FRAME: &str = "2026-12-01 17:42:08";

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    fn grey_jpeg() -> Vec<u8> {
        let grey = RgbaImage {
            width: 16,
            height: 16,
            pixels: [90, 90, 90, 255].repeat(256),
        };
        encode_jpeg(&grey, 80).unwrap()
    }

    fn write_nef(folder: &Path, name: &str, with_jpeg: bool) {
        std::fs::write(folder.join(format!("{name}.NEF")), b"raw bytes").unwrap();
        if with_jpeg {
            std::fs::write(folder.join(format!("{name}.jpg")), grey_jpeg()).unwrap();
        }
    }

    fn state_over(folder: &Path) -> State {
        let items: Arc<[Item]> = library::items_in_folder(folder).unwrap().items.into();
        let loader = Arc::new(Loader::new(items.clone(), false));
        let mut state = State::new(&items, loader, Keys::new(None), 1440.0);
        state.browsing.stage_grid_width(868.0);
        state.folder = Folder::at(folder);
        state.metadata = EditedPhotos::new(SidecarStore::new());
        for index in 0..state.photos.image_count() {
            let seconds = chrono::TimeDelta::seconds(index as i64 * 5);
            state
                .photos
                .stage_capture_time(index, at(FIRST_FRAME) + seconds);
        }
        state
    }

    fn wait_for_the_shift(state: &mut State, transaction: &mut Tx) {
        let give_up_at = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while state.capture_time_shifts.run.is_some() {
            assert!(
                std::time::Instant::now() < give_up_at,
                "the shift never ended"
            );
            state.apply_capture_time_shift_events(transaction);
            state.apply_batch_job_events();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        state.apply_batch_job_events();
    }

    fn shift_by_seconds(state: &mut State, seconds: u8, transaction: &mut Tx) {
        state.open_shift_time();
        state.shift_seconds_mut().unwrap().text = seconds.to_string();
        state.apply_shift_capture_time(transaction);
        wait_for_the_shift(state, transaction);
    }

    #[test]
    fn a_raw_and_its_heif_share_one_sidecar_that_is_shifted_and_rated_once() {
        let folder = tempfile::tempdir().unwrap();
        write_nef(folder.path(), "a", false);
        std::fs::write(folder.path().join("a.HIF"), b"picture").unwrap();
        let mut state = state_over(folder.path());
        let mut transaction = Tx::default();
        state.click(0, Mods::default());

        shift_by_seconds(&mut state, 10, &mut transaction);
        state.apply(Action::Rate3, &mut transaction);
        state.metadata.fence_saves().wait();

        let raw = folder.path().join("a.NEF");
        assert_eq!(sidecar_capture_time(&raw), Some(at("2026-12-01 17:42:18")));
        assert_eq!(read_photo_metadata(&raw).unwrap().rating.stars(), 3);
        assert!(!folder.path().join("a.HIF.xmp").exists());
    }

    fn shift_on_this_thread_until(
        state: &mut State,
        seconds: i64,
        stop_before: usize,
        transaction: &mut Tx,
    ) {
        let targets = state.shiftable_selection();
        let progress = JobProgress::Determinate {
            done: 0,
            total: targets.len(),
        };
        let job = state.batch_jobs.start(SHIFT_JOB_LABEL, progress, true);
        state.capture_time_shifts.run = Some(ShiftRun::default());
        let events = state.capture_time_shifts.events.post();
        let stopped_early = shift_each_photo(
            &targets,
            seconds,
            |position, _| match position < stop_before {
                true => ControlFlow::Continue(()),
                false => ControlFlow::Break(()),
            },
            |event| events.send(event),
        );
        events.send(ShiftEvent::Finished { stopped_early, job });
        wait_for_the_shift(state, transaction);
    }

    fn toast_message(state: &State) -> Option<String> {
        state.notices.toast().map(|toast| toast.message.clone())
    }

    fn select_everything(state: &mut State, transaction: &mut Tx) {
        state.click(0, Mods::default());
        state.apply(Action::SelectAll, transaction);
    }

    fn capture_times(state: &State) -> Vec<NaiveDateTime> {
        state
            .photos
            .records()
            .iter()
            .map(|record| record.capture_time.unwrap())
            .collect()
    }

    fn sidecar_text(folder: &Path, name: &str) -> Option<String> {
        std::fs::read_to_string(folder.join(format!("{name}.xmp"))).ok()
    }

    #[test]
    fn the_offset_reads_the_form_and_respects_the_sign() {
        let mut window = ShiftWindow::default();
        window.hours.text = "2".into();
        window.minutes.text = "5".into();
        window.seconds.text = "30".into();
        assert_eq!(window.offset_seconds(), 7530);
        window.backwards = true;
        assert_eq!(window.offset_seconds(), -7530);
    }

    #[test]
    fn minute_and_second_fields_never_pass_fifty_nine() {
        let mut window = ShiftWindow::default();
        window.hours.text = "99".into();
        window.minutes.text = "75".into();
        window.seconds.text = "75".into();
        assert_eq!(window.offset_seconds(), 99 * 3600 + 59 * 60 + 59);
    }

    #[test]
    fn one_undo_restores_the_whole_selection_and_redo_shifts_it_again() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            write_nef(folder.path(), name, false);
        }
        std::fs::write(
            folder.path().join("b.xmp"),
            photorig_meta::packet_for(&photorig_meta::PhotoMetadata::default()),
        )
        .unwrap();
        let untouched_sidecar = sidecar_text(folder.path(), "b");
        let mut state = state_over(folder.path());
        let original_times = capture_times(&state);
        let mut transaction = Tx::default();
        select_everything(&mut state, &mut transaction);

        shift_by_seconds(&mut state, 30, &mut transaction);
        let shifted_times = capture_times(&state);
        state.apply(Action::Undo, &mut transaction);

        assert_eq!(
            shifted_times[0],
            original_times[0] + chrono::TimeDelta::seconds(30)
        );
        assert_eq!(capture_times(&state), original_times);
        assert!(sidecar_text(folder.path(), "a").is_none());
        assert_eq!(sidecar_text(folder.path(), "b"), untouched_sidecar);

        state.apply(Action::Redo, &mut transaction);

        assert_eq!(capture_times(&state), shifted_times);
        assert_eq!(
            sidecar_capture_time(&folder.path().join("c.NEF")),
            Some(shifted_times[2])
        );
    }

    #[test]
    fn the_toast_undo_button_undoes_the_shift_too() {
        let folder = tempfile::tempdir().unwrap();
        write_nef(folder.path(), "a", false);
        let mut state = state_over(folder.path());
        let original_times = capture_times(&state);
        let mut transaction = Tx::default();
        state.click(0, Mods::default());

        shift_by_seconds(&mut state, 10, &mut transaction);
        state.undo_from_toast(&mut transaction);

        assert_eq!(capture_times(&state), original_times);
        assert!(sidecar_text(folder.path(), "a").is_none());
    }

    #[test]
    fn a_shift_on_a_pair_moves_the_jpegs_dates_and_undo_restores_them() {
        let folder = tempfile::tempdir().unwrap();
        write_nef(folder.path(), "a", true);
        let mut state = state_over(folder.path());
        let mut transaction = Tx::default();
        state.click(0, Mods::default());
        let jpeg = folder.path().join("a.jpg");

        shift_by_seconds(&mut state, 45, &mut transaction);

        let shifted = at("2026-12-01 17:42:53");
        assert_eq!(
            sidecar_capture_time(&folder.path().join("a.NEF")),
            Some(shifted)
        );
        assert_eq!(
            read_photo_metadata(&jpeg)
                .unwrap()
                .fields
                .date_created
                .as_deref(),
            Some("2026-12-01T17:42:53")
        );

        state.apply(Action::Undo, &mut transaction);

        assert_eq!(
            read_photo_metadata(&jpeg).unwrap().fields.date_created,
            None
        );
        assert!(sidecar_text(folder.path(), "a").is_none());
    }

    #[test]
    fn a_metadata_edit_after_a_shift_keeps_the_shifted_dates() {
        let folder = tempfile::tempdir().unwrap();
        write_nef(folder.path(), "a", false);
        let mut state = state_over(folder.path());
        let mut transaction = Tx::default();
        state.click(0, Mods::default());
        let photo = state.open_metadata(0).unwrap();

        shift_by_seconds(&mut state, 20, &mut transaction);
        let mut edited = state.metadata.fields(photo).unwrap().clone();
        edited.city = Some("Bonn".into());
        state.metadata.write(vec![(photo, edited)]);
        state.metadata.wait_for_saves();

        let sidecar = sidecar_text(folder.path(), "a").unwrap();
        assert!(
            sidecar.contains("<photoshop:DateCreated>2026-12-01T17:42:28</photoshop:DateCreated>")
        );
        assert_eq!(
            sidecar_capture_time(&folder.path().join("a.NEF")),
            Some(at("2026-12-01 17:42:28"))
        );
    }

    #[test]
    fn a_shift_stopped_part_way_keeps_the_photos_it_shifted_and_can_be_undone() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            write_nef(folder.path(), name, false);
        }
        let mut state = state_over(folder.path());
        let original_times = capture_times(&state);
        let mut transaction = Tx::default();
        select_everything(&mut state, &mut transaction);

        shift_on_this_thread_until(&mut state, 30, 2, &mut transaction);

        let times = capture_times(&state);
        assert_eq!(times[0], original_times[0] + chrono::TimeDelta::seconds(30));
        assert_eq!(times[1], original_times[1] + chrono::TimeDelta::seconds(30));
        assert_eq!(times[2], original_times[2]);
        assert!(sidecar_text(folder.path(), "b").is_some());
        assert!(sidecar_text(folder.path(), "c").is_none());
        assert_eq!(
            toast_message(&state).as_deref(),
            Some("Time shift stopped after 2 photos")
        );
        state.apply(Action::Undo, &mut transaction);
        assert_eq!(capture_times(&state), original_times);
        assert!(sidecar_text(folder.path(), "a").is_none());
        assert!(sidecar_text(folder.path(), "b").is_none());
    }

    #[test]
    fn a_shift_stopped_after_one_photo_says_so_in_the_singular() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a", "b"] {
            write_nef(folder.path(), name, false);
        }
        let mut state = state_over(folder.path());
        let mut transaction = Tx::default();
        select_everything(&mut state, &mut transaction);

        shift_on_this_thread_until(&mut state, 30, 1, &mut transaction);

        assert_eq!(
            toast_message(&state).as_deref(),
            Some("Time shift stopped after 1 photo")
        );
    }

    #[test]
    fn a_shift_stopped_before_the_first_photo_changes_nothing_and_says_cancelled() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a", "b"] {
            write_nef(folder.path(), name, false);
        }
        let mut state = state_over(folder.path());
        let original_times = capture_times(&state);
        let mut transaction = Tx::default();
        select_everything(&mut state, &mut transaction);

        shift_on_this_thread_until(&mut state, 30, 0, &mut transaction);

        assert_eq!(capture_times(&state), original_times);
        assert!(sidecar_text(folder.path(), "a").is_none());
        assert_eq!(
            toast_message(&state).as_deref(),
            Some(SHIFT_CANCELLED_NOTICE)
        );
        assert!(state.notices.toast().unwrap().undo.is_none());
        assert!(
            state
                .file_history
                .take_latest_capture_time_shift()
                .is_none()
        );
        assert!(state.batch_jobs.is_idle());
    }

    #[test]
    fn the_worker_stops_at_the_cancel_request_before_touching_the_next_photo() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            write_nef(folder.path(), name, false);
        }
        let mut state = state_over(folder.path());
        let mut transaction = Tx::default();
        select_everything(&mut state, &mut transaction);
        let targets = state.shiftable_selection();
        let mut jobs = BatchJobs::default();
        let job = jobs.start(SHIFT_JOB_LABEL, JobProgress::Indeterminate, true);
        let mut reported = Vec::new();

        let stopped_early = shift_each_photo(
            &targets,
            30,
            |position, record| {
                if position == 1 {
                    jobs.cancel(job.id());
                }
                announce_photo_unless_cancelled(&job, &WorkGate::default(), position, record)
            },
            |event| reported.push(event),
        );

        assert!(stopped_early);
        assert_eq!(reported.len(), 1);
        assert!(sidecar_text(folder.path(), "a").is_some());
        assert!(sidecar_text(folder.path(), "b").is_none());
    }

    #[test]
    fn a_shift_that_ran_to_the_end_is_not_reported_as_stopped() {
        let folder = tempfile::tempdir().unwrap();
        write_nef(folder.path(), "a", false);
        let mut state = state_over(folder.path());
        let mut transaction = Tx::default();
        state.click(0, Mods::default());

        shift_on_this_thread_until(&mut state, 30, 1, &mut transaction);

        assert_eq!(toast_message(&state).as_deref(), Some("Shifted 1 photo"));
        assert!(state.notices.toast().unwrap().undo.is_some());
    }

    #[test]
    fn photos_that_no_longer_match_the_listing_are_left_alone_and_cannot_be_undone() {
        let folder = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        write_nef(folder.path(), "a", false);
        write_nef(other.path(), "z", false);
        let mut state = state_over(folder.path());
        let mut transaction = Tx::default();
        state.click(0, Mods::default());
        state.capture_time_shifts.hold_the_worker();

        state.open_shift_time();
        state.shift_seconds_mut().unwrap().text = "30".into();
        state.apply_shift_capture_time(&mut transaction);
        let items: Arc<[Item]> = library::items_in_folder(other.path()).unwrap().items.into();
        state.photos.relist(&items);
        state.photos.stage_capture_time(0, at(FIRST_FRAME));
        state.capture_time_shifts.release_the_worker();
        wait_for_the_shift(&mut state, &mut transaction);

        assert_eq!(capture_times(&state), [at(FIRST_FRAME)]);
        assert!(sidecar_text(folder.path(), "a").is_some());
        assert!(sidecar_text(other.path(), "z").is_none());
        assert_eq!(toast_message(&state).as_deref(), Some("Shifted 1 photo"));
        assert!(state.notices.toast().unwrap().undo.is_none());
        assert!(
            state
                .file_history
                .take_latest_capture_time_shift()
                .is_none()
        );
    }

    #[test]
    fn a_second_shift_cannot_start_while_one_runs_and_undo_waits_too() {
        let folder = tempfile::tempdir().unwrap();
        write_nef(folder.path(), "a", false);
        let mut state = state_over(folder.path());
        let mut transaction = Tx::default();
        state.click(0, Mods::default());
        state.capture_time_shifts.hold_the_worker();
        state.open_shift_time();
        state.shift_seconds_mut().unwrap().text = "30".into();
        state.apply_shift_capture_time(&mut transaction);

        assert!(state.open_shift_time());
        assert!(matches!(state.overlay.top, Overlay::None));
        assert_eq!(toast_message(&state).as_deref(), Some(SHIFT_RUNNING_NOTICE));
        assert!(!state.undo_capture_time_shift(&mut transaction));
        assert!(!state.redo_capture_time_shift(&mut transaction));

        state.capture_time_shifts.release_the_worker();
        wait_for_the_shift(&mut state, &mut transaction);
        assert!(state.batch_jobs.is_idle());
    }

    #[test]
    fn a_photo_adopted_before_the_folder_changed_is_not_undoable_in_the_new_folder() {
        let folder = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        for name in ["a", "b"] {
            write_nef(folder.path(), name, false);
        }
        for name in ["x", "y"] {
            write_nef(other.path(), name, false);
        }
        let mut state = state_over(folder.path());
        let mut transaction = Tx::default();
        select_everything(&mut state, &mut transaction);
        let targets = state.shiftable_selection();
        let progress = JobProgress::Determinate {
            done: 0,
            total: targets.len(),
        };
        let job = state.batch_jobs.start(SHIFT_JOB_LABEL, progress, true);
        state.capture_time_shifts.run = Some(ShiftRun::default());
        let events = state.capture_time_shifts.events.post();
        let (first, _) = shift_files_of(&targets[0], 30);
        events.send(ShiftEvent::Shifted(first.unwrap()));
        state.apply_capture_time_shift_events(&mut transaction);

        let items: Arc<[Item]> = library::items_in_folder(other.path()).unwrap().items.into();
        state.photos.relist(&items);
        for index in 0..state.photos.image_count() {
            state.photos.stage_capture_time(index, at(FIRST_FRAME));
        }
        let (second, _) = shift_files_of(&targets[1], 30);
        events.send(ShiftEvent::Shifted(second.unwrap()));
        events.send(ShiftEvent::Finished {
            stopped_early: false,
            job,
        });
        wait_for_the_shift(&mut state, &mut transaction);

        assert_eq!(capture_times(&state), [at(FIRST_FRAME), at(FIRST_FRAME)]);
        assert_eq!(toast_message(&state).as_deref(), Some("Shifted 2 photos"));
        assert!(state.notices.toast().unwrap().undo.is_none());
        assert!(
            state
                .file_history
                .take_latest_capture_time_shift()
                .is_none()
        );
        assert_eq!(state.metadata.next_to_undo(), None);
    }
}
