use std::path::PathBuf;

use chrono::NaiveDateTime;
use cull_core::{ImageId, ImageRecord};
use cull_meta::{
    CaptureTimeShift, MetaError, StoredCaptureDates, redo_capture_time_shift, shift_capture_time,
    undo_capture_time_shift,
};
use rune::Tx;

use super::metadata_commands::counted;
use super::{LatestChange, ShiftWindow, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShiftedFile {
    Primary,
    Companion,
}

#[derive(Debug, Clone)]
struct ShiftedPhoto {
    photo: ImageId,
    before: NaiveDateTime,
    after: NaiveDateTime,
    files: Vec<(ShiftedFile, CaptureTimeShift)>,
}

#[derive(Debug, Clone)]
pub(crate) struct CaptureTimeStep {
    photos: Vec<ShiftedPhoto>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CaptureTimeHistory {
    done: Vec<CaptureTimeStep>,
    undone: Vec<CaptureTimeStep>,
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
}

impl State {
    pub(crate) fn open_shift_time(&mut self) -> bool {
        if self.selected_indices().is_empty() {
            return false;
        }
        self.commit_open_field();
        self.shift_window = ShiftWindow::default();
        self.overlay = super::Overlay::ShiftTime;
        true
    }

    pub(crate) fn set_shift_direction(&mut self, backwards: bool) {
        self.shift_window.backwards = backwards;
    }

    pub(crate) fn shift_goes_backwards(&self) -> bool {
        self.shift_window.backwards
    }

    pub(crate) fn shift_offset_seconds(&self) -> i64 {
        let sign = match self.shift_window.backwards {
            true => -1,
            false => 1,
        };
        let seconds_of = |text: &str, most: i64| {
            text.trim()
                .chars()
                .take(3)
                .filter(|character| character.is_ascii_digit())
                .collect::<String>()
                .parse::<i64>()
                .map(|value| value.min(most))
                .unwrap_or(0)
        };
        let hours = seconds_of(&self.shift_window.hours.text, 999);
        let minutes = seconds_of(&self.shift_window.minutes.text, 59);
        let seconds = seconds_of(&self.shift_window.seconds.text, 59);
        sign * (hours * 3600 + minutes * 60 + seconds)
    }

    pub(crate) fn shifted_time_preview(&self) -> Option<(NaiveDateTime, NaiveDateTime)> {
        let record = self.records.get(self.cursor)?;
        let before = record.capture_time?;
        let after = before
            .checked_add_signed(chrono::TimeDelta::seconds(self.shift_offset_seconds()))
            .filter(|&after| after != before)?;
        Some((before, after))
    }

    pub(crate) fn shift_target_count(&self) -> usize {
        self.selected_indices()
            .into_iter()
            .filter(|&index| self.records.get(index).is_some_and(has_a_clock_time))
            .count()
    }

    pub(crate) fn apply_shift_capture_time(&mut self, transaction: &mut Tx) -> bool {
        let offset = self.shift_offset_seconds();
        let targets = self.shiftable_selection();
        if offset == 0 || targets.is_empty() {
            return false;
        }
        self.metadata.wait_for_saves();
        let (photos, failures) = shift_each_photo(&targets, offset);
        self.close_overlay();
        let shifted = !photos.is_empty();
        if shifted {
            let step = CaptureTimeStep { photos };
            self.adopt_capture_times(&step, Direction::Forward, transaction);
            self.show_capture_time_toast(step.photos.len());
            self.capture_time_history.done.push(step);
            self.capture_time_history.undone.clear();
            self.latest_change = LatestChange::CaptureTime;
        }
        for failure in failures {
            self.report_problem("Cannot shift capture time", &failure);
        }
        shifted
    }

    pub(super) fn undo_or_redo_capture_time(
        &mut self,
        action: cull_core::Action,
        transaction: &mut Tx,
    ) -> Option<bool> {
        match (action, self.latest_change) {
            (cull_core::Action::Undo, LatestChange::CaptureTime) => {
                Some(self.undo_capture_time_shift(transaction))
            }
            (cull_core::Action::Undo, LatestChange::UndoneCaptureTime) => {
                self.latest_change = LatestChange::Metadata;
                None
            }
            (cull_core::Action::Redo, LatestChange::UndoneCaptureTime) => {
                Some(self.redo_capture_time_shift(transaction))
            }
            _ => None,
        }
    }

    pub(crate) fn undo_capture_time_shift(&mut self, transaction: &mut Tx) -> bool {
        let Some(step) = self.capture_time_history.done.pop() else {
            return false;
        };
        self.metadata.wait_for_saves();
        let failures = self.rewrite_files_of(&step, Direction::Backward);
        self.adopt_capture_times(&step, Direction::Backward, transaction);
        self.capture_time_history.undone.push(step);
        self.latest_change = LatestChange::UndoneCaptureTime;
        self.dismiss_undo_toast();
        self.report_shift_failures(failures);
        true
    }

    fn redo_capture_time_shift(&mut self, transaction: &mut Tx) -> bool {
        let Some(step) = self.capture_time_history.undone.pop() else {
            return false;
        };
        self.metadata.wait_for_saves();
        let failures = self.rewrite_files_of(&step, Direction::Forward);
        self.adopt_capture_times(&step, Direction::Forward, transaction);
        self.capture_time_history.done.push(step);
        self.latest_change = LatestChange::CaptureTime;
        self.report_shift_failures(failures);
        true
    }

    fn shiftable_selection(&self) -> Vec<ImageRecord> {
        self.selected_indices()
            .into_iter()
            .filter_map(|index| self.records.get(index))
            .filter(|record| has_a_clock_time(record))
            .cloned()
            .collect()
    }

    fn rewrite_files_of(&self, step: &CaptureTimeStep, direction: Direction) -> Vec<ShiftError> {
        let mut failures = Vec::new();
        for photo in &step.photos {
            for (file, shift) in &photo.files {
                let Some(path) = self.path_of(photo.photo, *file) else {
                    continue;
                };
                let written = match direction {
                    Direction::Forward => redo_capture_time_shift(&path, shift),
                    Direction::Backward => undo_capture_time_shift(&path, shift),
                };
                if let Err(source) = written {
                    failures.push(ShiftError::File { path, source });
                }
            }
        }
        failures
    }

    fn path_of(&self, photo: ImageId, file: ShiftedFile) -> Option<PathBuf> {
        let record = self
            .records
            .get(photo.0 as usize)
            .filter(|record| record.id == photo)?;
        match file {
            ShiftedFile::Primary => Some(record.path.clone()),
            ShiftedFile::Companion => record.companion.clone(),
        }
    }

    fn adopt_capture_times(
        &mut self,
        step: &CaptureTimeStep,
        direction: Direction,
        transaction: &mut Tx,
    ) {
        for photo in &step.photos {
            let shown = match direction {
                Direction::Forward => photo.after,
                Direction::Backward => photo.before,
            };
            self.show_capture_time_of(photo.photo, shown);
            if let Some(date_created) = date_created_after(photo, direction) {
                self.metadata.adopt_date_created(photo.photo, date_created);
            }
        }
        if self.settings.general.sort == crate::settings::SortOrder::CaptureTime {
            self.refresh_order(transaction);
        }
        self.refresh_inspector();
    }

    fn show_capture_time_of(&mut self, photo: ImageId, time: NaiveDateTime) {
        if let Some(record) = self
            .records
            .get_mut(photo.0 as usize)
            .filter(|record| record.id == photo)
        {
            record.capture_time = Some(time);
        }
    }

    fn show_capture_time_toast(&mut self, photo_count: usize) {
        self.show_capture_time_undo_toast(format!("Shifted {}", counted(photo_count, "photo")));
    }

    fn report_shift_failures(&mut self, failures: Vec<ShiftError>) {
        for failure in failures {
            self.report_problem("Cannot shift capture time", &failure);
        }
    }
}

fn shift_each_photo(targets: &[ImageRecord], offset: i64) -> (Vec<ShiftedPhoto>, Vec<ShiftError>) {
    let mut photos = Vec::new();
    let mut failures = Vec::new();
    for record in targets {
        let (shifted, problems) = shift_files_of(record, offset);
        photos.extend(shifted);
        failures.extend(problems);
    }
    (photos, failures)
}

fn shift_files_of(record: &ImageRecord, offset: i64) -> (Option<ShiftedPhoto>, Vec<ShiftError>) {
    let before = record
        .capture_time
        .expect("a shift target has a clock time");
    let files = [
        Some((ShiftedFile::Primary, record.path.clone())),
        record
            .companion
            .clone()
            .map(|path| (ShiftedFile::Companion, path)),
    ];
    let mut shifts = Vec::new();
    let mut failures = Vec::new();
    for (file, path) in files.into_iter().flatten() {
        match shift_capture_time(&path, before, offset) {
            Ok(Some(shift)) => shifts.push((file, shift)),
            Ok(None) => {}
            Err(source) => failures.push(ShiftError::File { path, source }),
        }
    }
    let after = shifts.first().map(|(_, shift)| shift.after);
    let shifted = after.map(|after| ShiftedPhoto {
        photo: record.id,
        before,
        after,
        files: shifts,
    });
    (shifted, failures)
}

fn date_created_after(photo: &ShiftedPhoto, direction: Direction) -> Option<Option<String>> {
    let (_, primary) = photo
        .files
        .iter()
        .find(|(file, _)| *file == ShiftedFile::Primary)?;
    Some(match direction {
        Direction::Forward => StoredCaptureDates::at(primary.after).photoshop_date_created,
        Direction::Backward => primary.previous_dates.photoshop_date_created.clone(),
    })
}

fn has_a_clock_time(record: &ImageRecord) -> bool {
    record.capture_time.is_some()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use chrono::NaiveDateTime;
    use cull_core::Action;
    use cull_meta::{read_photo_metadata, sidecar_capture_time};
    use cull_preview::{RgbaImage, encode_jpeg};
    use rune::{Mods, Tx};

    use super::*;
    use crate::library::{self, Item};
    use crate::loader::Loader;
    use crate::metadata::{EditedPhotos, SidecarStore};
    use crate::state::{Folder, Keys};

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
        let items: Arc<[Item]> = library::items_in_folder(folder).unwrap().into();
        let loader = Arc::new(Loader::new(items.clone(), false));
        let mut state = State::new(&items, loader, Keys::new(None), 1440.0);
        state.grid.width = 868.0;
        state.folder = Folder::at(folder);
        state.metadata = EditedPhotos::new(SidecarStore::new());
        for (index, record) in state.records.iter_mut().enumerate() {
            let seconds = chrono::TimeDelta::seconds(index as i64 * 5);
            record.capture_time = Some(at(FIRST_FRAME) + seconds);
        }
        state
    }

    fn shift_by_seconds(state: &mut State, seconds: u8, transaction: &mut Tx) {
        state.open_shift_time();
        state.shift_window.seconds.text = seconds.to_string();
        state.apply_shift_capture_time(transaction);
    }

    fn select_everything(state: &mut State, transaction: &mut Tx) {
        state.click(0, Mods::default());
        state.apply(Action::SelectAll, transaction);
    }

    fn capture_times(state: &State) -> Vec<NaiveDateTime> {
        state
            .records
            .iter()
            .map(|record| record.capture_time.unwrap())
            .collect()
    }

    fn sidecar_text(folder: &Path, name: &str) -> Option<String> {
        std::fs::read_to_string(folder.join(format!("{name}.xmp"))).ok()
    }

    #[test]
    fn the_offset_reads_the_form_and_respects_the_sign() {
        let mut state = crate::state::tests::five_column_state(1);
        state.shift_window.hours.text = "2".into();
        state.shift_window.minutes.text = "5".into();
        state.shift_window.seconds.text = "30".into();
        assert_eq!(state.shift_offset_seconds(), 7530);
        state.set_shift_direction(true);
        assert_eq!(state.shift_offset_seconds(), -7530);
    }

    #[test]
    fn minute_and_second_fields_never_pass_fifty_nine() {
        let mut state = crate::state::tests::five_column_state(1);
        state.shift_window.hours.text = "99".into();
        state.shift_window.minutes.text = "75".into();
        state.shift_window.seconds.text = "75".into();
        assert_eq!(state.shift_offset_seconds(), 99 * 3600 + 59 * 60 + 59);
    }

    #[test]
    fn one_undo_restores_the_whole_selection_and_redo_shifts_it_again() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            write_nef(folder.path(), name, false);
        }
        std::fs::write(
            folder.path().join("b.xmp"),
            cull_meta::packet_for(&cull_meta::PhotoMetadata::default()),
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
}
