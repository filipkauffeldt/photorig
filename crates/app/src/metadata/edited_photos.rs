use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use photorig_core::{ColorLabel, ImageId, MetadataFields, Orientation, Rating};
use photorig_meta::{MetaError, PhotoMetadata};
use rune::Waker;

use super::background_open::{
    OpenRead, OpenRequest, OpenWanted, OpeningSeveral, open_each_in_background, open_worker,
};
use super::background_read::{BackgroundRead, FieldsRead, read_fields_in_background};
use super::field::{changed_fields, search_text_of};
use super::history::{
    History, NextStep, OutsideStep, PhotoChange, SideChange, Step, StepId, replace_where_unchanged,
};
use super::store::{MemoryStore, MetadataStore, SaveFence, SaveWave};
use crate::inbox::Inbox;
use crate::latest_request_worker::LatestRequestWorker;
use crate::work_gate::WorkGate;

#[derive(Debug, thiserror::Error)]
pub(crate) enum MetadataError {
    #[error("could not read the metadata of {path}")]
    Load { path: PathBuf, source: MetaError },
    #[error("could not save the metadata of {path}")]
    Save { path: PathBuf, source: MetaError },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) step: StepId,
    pub(crate) field_count: usize,
    pub(crate) photo_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Marks {
    pub(crate) rating: Rating,
    pub(crate) label: Option<ColorLabel>,
    pub(crate) tagged: bool,
    pub(crate) orientation: Option<Orientation>,
}

pub(super) struct Companion {
    pub(super) path: PathBuf,
    pub(super) orientation: Option<Orientation>,
}

impl Companion {
    fn mirror_of(&self, metadata: &PhotoMetadata) -> PhotoMetadata {
        PhotoMetadata {
            orientation: self.orientation,
            ..metadata.clone()
        }
    }
}

struct OpenPhoto {
    path: PathBuf,
    companion: Option<Companion>,
    metadata: PhotoMetadata,
    search_text: OnceLock<String>,
}

impl OpenPhoto {
    fn search_text(&self) -> &str {
        self.search_text
            .get_or_init(|| search_text_of(&self.metadata.fields))
    }

    fn fields_mut(&mut self) -> &mut MetadataFields {
        self.search_text = OnceLock::new();
        &mut self.metadata.fields
    }
}

struct ForgottenPhoto {
    path: PathBuf,
    companion: Option<PathBuf>,
}

impl ForgottenPhoto {
    fn of(open: OpenPhoto) -> Self {
        Self {
            path: open.path,
            companion: open.companion.map(|companion| companion.path),
        }
    }
}

struct ScannedText {
    search_text: String,
    fields: MetadataFields,
}

pub(crate) struct EditedPhotos {
    store: Box<dyn MetadataStore>,
    open: HashMap<ImageId, OpenPhoto>,
    forgotten: HashMap<ImageId, ForgottenPhoto>,
    scanned: HashMap<ImageId, ScannedText>,
    reading_in_background: HashSet<ImageId>,
    background_read: Option<BackgroundRead>,
    background_reads: Inbox<Vec<FieldsRead>>,
    background_opens: Inbox<OpenRead>,
    open_worker: LatestRequestWorker<OpenRequest>,
    open_generation: u64,
    open_gate: WorkGate,
    fields_version: u64,
    history: History,
}

pub(crate) struct OpenedInBackground {
    pub(crate) opened: Vec<ImageId>,
    pub(crate) failures: Vec<MetadataError>,
    pub(crate) arrived: Vec<ImageId>,
}

impl EditedPhotos {
    pub(crate) fn new(store: impl MetadataStore + 'static) -> Self {
        Self::over(Box::new(store))
    }

    pub(crate) fn starting_afresh_after(&mut self, saves_flushed: SaveFence) -> Self {
        let store = std::mem::replace(&mut self.store, Box::new(MemoryStore::default()));
        Self::over(store.for_the_next_folder(saves_flushed))
    }

    fn over(store: Box<dyn MetadataStore>) -> Self {
        let background_opens = Inbox::default();
        Self {
            store,
            open: HashMap::new(),
            forgotten: HashMap::new(),
            scanned: HashMap::new(),
            reading_in_background: HashSet::new(),
            background_read: None,
            background_reads: Inbox::default(),
            open_worker: open_worker(background_opens.post()),
            background_opens,
            open_generation: 0,
            open_gate: WorkGate::default(),
            fields_version: 0,
            history: History::default(),
        }
    }

    pub(crate) fn open(
        &mut self,
        photo: ImageId,
        path: &Path,
        companion: Option<&Path>,
    ) -> Result<(), MetadataError> {
        if self.open.contains_key(&photo) {
            return Ok(());
        }
        let metadata = self
            .store
            .load(path)
            .map_err(|source| MetadataError::Load {
                path: path.to_owned(),
                source,
            })?;
        let companion = companion.and_then(|jpeg| self.read_companion(jpeg));
        self.adopt(photo, path.to_owned(), companion, metadata);
        Ok(())
    }

    pub(crate) fn open_in_background(
        &mut self,
        photo: ImageId,
        path: &Path,
        companion: Option<&Path>,
    ) -> Result<(), MetadataError> {
        if self.open.contains_key(&photo) {
            return Ok(());
        }
        let request = OpenRequest {
            generation: self.open_generation,
            photo,
            path: path.to_owned(),
            companion: companion.map(Path::to_owned),
            read: self.store.background_reader(),
        };
        let Err(error) = self.open_worker.request(request) else {
            return Ok(());
        };
        eprintln!("metadata: {error}; opening on the UI thread");
        self.open(photo, path, companion)
    }

    pub(crate) fn open_several_in_background(
        &mut self,
        wanted: Vec<OpenWanted>,
    ) -> Option<OpeningSeveral> {
        let started = open_each_in_background(
            wanted,
            self.open_generation,
            self.store.background_reader(),
            self.open_gate.clone(),
            self.background_opens.post(),
        );
        match started {
            Ok(opening) => Some(opening),
            Err(error) => {
                eprintln!("metadata: {error}; opening on the UI thread");
                None
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn hold_background_opens(&self) {
        self.open_gate.hold();
    }

    #[cfg(test)]
    pub(crate) fn release_background_opens(&self) {
        self.open_gate.release();
    }

    pub(crate) fn take_background_opens(&mut self) -> OpenedInBackground {
        let mut opened = Vec::new();
        let mut failures = Vec::new();
        let mut arrived = Vec::new();
        for read in self.background_opens.take() {
            let from_the_current_listing = read.generation == self.open_generation;
            if !from_the_current_listing {
                continue;
            }
            arrived.push(read.photo);
            if self.open.contains_key(&read.photo) {
                continue;
            }
            match read.metadata {
                Ok(metadata) => {
                    self.adopt(read.photo, read.path, read.companion, metadata);
                    opened.push(read.photo);
                }
                Err(source) => failures.push(MetadataError::Load {
                    path: read.path,
                    source,
                }),
            }
        }
        OpenedInBackground {
            opened,
            failures,
            arrived,
        }
    }

    fn adopt(
        &mut self,
        photo: ImageId,
        path: PathBuf,
        companion: Option<Companion>,
        metadata: PhotoMetadata,
    ) {
        self.fields_version += 1;
        self.forgotten.remove(&photo);
        self.open.insert(
            photo,
            OpenPhoto {
                path,
                companion,
                metadata,
                search_text: OnceLock::new(),
            },
        );
    }

    pub(crate) fn forget_what_was_read_of(&mut self, photo: ImageId) {
        if let Some(open) = self.open.remove(&photo) {
            self.forgotten.insert(photo, ForgottenPhoto::of(open));
        }
        self.open_generation += 1;
        self.fields_version += 1;
        self.scanned.remove(&photo);
    }

    pub(crate) fn fields_version(&self) -> u64 {
        self.fields_version
    }

    pub(crate) fn note_scanned_fields(&mut self, photo: ImageId, fields: MetadataFields) {
        self.fields_version += 1;
        let search_text = search_text_of(&fields).trim().to_owned();
        self.scanned.insert(
            photo,
            ScannedText {
                search_text,
                fields,
            },
        );
    }

    pub(crate) fn search_text(&self, photo: ImageId) -> &str {
        match self.open.get(&photo) {
            Some(open) => open.search_text(),
            None => self
                .scanned
                .get(&photo)
                .map_or("", |scanned| scanned.search_text.as_str()),
        }
    }

    pub(crate) fn searchable_fields(&self, photo: ImageId) -> Option<&MetadataFields> {
        match self.open.get(&photo) {
            Some(open) => Some(&open.metadata.fields),
            None => self.scanned.get(&photo).map(|scanned| &scanned.fields),
        }
    }

    pub(crate) fn take_searchable_fields(&mut self, photo: ImageId) -> Option<MetadataFields> {
        self.open_generation += 1;
        self.fields_version += 1;
        match self.open.remove(&photo) {
            Some(open) => Some(open.metadata.fields),
            None => self.scanned.remove(&photo).map(|scanned| scanned.fields),
        }
    }

    pub(crate) fn read_in_background(&mut self, photos: Vec<(ImageId, PathBuf)>) {
        if !photos
            .iter()
            .any(|(photo, _)| self.knows_nothing_of(*photo))
        {
            return;
        }
        self.stop_reading_in_background();
        let unknown: Vec<(ImageId, PathBuf)> = photos
            .into_iter()
            .filter(|(photo, _)| self.knows_nothing_of(*photo))
            .collect();
        let reader = self.store.background_reader();
        let photos_asked_for: Vec<ImageId> = unknown.iter().map(|(photo, _)| *photo).collect();
        match read_fields_in_background(unknown, reader, self.background_reads.post()) {
            Ok(read) => {
                self.background_read = Some(read);
                self.reading_in_background.extend(photos_asked_for);
            }
            Err(error) => eprintln!("metadata: {error}; find searches the photos already read"),
        }
    }

    fn stop_reading_in_background(&mut self) {
        self.background_read = None;
        self.reading_in_background.clear();
    }

    pub(crate) fn is_reading_in_background(&self) -> bool {
        !self.reading_in_background.is_empty()
    }

    pub(crate) fn take_background_reads(&mut self) -> bool {
        let arrived: Vec<FieldsRead> = self.background_reads.take().into_iter().flatten().collect();
        let any_arrived = !arrived.is_empty();
        for read in arrived {
            self.reading_in_background.remove(&read.photo);
            if !self.open.contains_key(&read.photo) && !self.scanned.contains_key(&read.photo) {
                self.note_scanned_fields(read.photo, read.fields);
            }
        }
        any_arrived
    }

    fn knows_nothing_of(&self, photo: ImageId) -> bool {
        !self.open.contains_key(&photo)
            && !self.scanned.contains_key(&photo)
            && !self.reading_in_background.contains(&photo)
    }

    pub(crate) fn is_open(&self, photo: ImageId) -> bool {
        self.open.contains_key(&photo)
    }

    pub(crate) fn fields(&self, photo: ImageId) -> Option<&MetadataFields> {
        self.open.get(&photo).map(|open| &open.metadata.fields)
    }

    pub(crate) fn marks(&self, photo: ImageId) -> Option<Marks> {
        let metadata = &self.open.get(&photo)?.metadata;
        Some(Marks {
            rating: metadata.rating,
            label: metadata.label,
            tagged: metadata.tagged,
            orientation: metadata.orientation,
        })
    }

    pub(crate) fn save_marks(&mut self, marked: Vec<(ImageId, Marks)>) -> Option<StepId> {
        let changes: Vec<PhotoChange> = marked
            .into_iter()
            .filter_map(|(photo, marks)| self.apply_marks(photo, marks))
            .collect();
        if changes.is_empty() {
            return None;
        }
        for change in &changes {
            self.save(change.photo);
        }
        Some(self.history.record(changes))
    }

    pub(crate) fn adopt_date_created(&mut self, photo: ImageId, date_created: Option<String>) {
        if let Some(fields) = self.unsaved_fields_mut(photo) {
            fields.date_created = date_created;
        }
    }

    pub(crate) fn unsaved_fields_mut(&mut self, photo: ImageId) -> Option<&mut MetadataFields> {
        let open = self.open.get_mut(&photo)?;
        self.fields_version += 1;
        Some(open.fields_mut())
    }

    pub(crate) fn commit_edits_since(&mut self, photo: ImageId, before: MetadataFields) -> bool {
        let Some(after) = self.fields(photo).filter(|after| **after != before) else {
            return false;
        };
        let after = after.clone();
        self.history
            .record(vec![PhotoChange::of_fields(photo, before, after)]);
        self.save(photo);
        true
    }

    pub(crate) fn write(&mut self, writes: Vec<(ImageId, MetadataFields)>) -> Option<Written> {
        let changes = self.apply_writes(writes);
        if changes.is_empty() {
            return None;
        }
        let photos: Vec<ImageId> = changes.iter().map(|change| change.photo).collect();
        let field_count = count_changed_fields(&changes);
        let step = self.history.record(changes);
        for &photo in &photos {
            self.save(photo);
        }
        Some(Written {
            step,
            field_count,
            photo_count: photos.len(),
        })
    }

    pub(crate) fn contact_info(&self, photo: ImageId) -> Option<Option<String>> {
        let metadata = &self.open.get(&photo)?.metadata;
        Some(metadata.creator_contact_info.clone())
    }

    pub(crate) fn write_templated(&mut self, writes: Vec<TemplatedWrite>) -> Option<Written> {
        let changes: Vec<PhotoChange> = writes
            .into_iter()
            .filter_map(|write| self.apply_templated(write))
            .collect();
        if changes.is_empty() {
            return None;
        }
        let photos: Vec<ImageId> = changes.iter().map(|change| change.photo).collect();
        let side_values: usize = changes
            .iter()
            .map(|change| change.side.changed_values())
            .sum();
        let field_count = count_changed_fields(&changes) + side_values;
        let step = self.history.record(changes);
        for &photo in &photos {
            self.save(photo);
        }
        Some(Written {
            step,
            field_count,
            photo_count: photos.len(),
        })
    }

    pub(crate) fn next_to_undo(&self) -> Option<NextStep> {
        self.history.next_to_undo()
    }

    pub(crate) fn next_to_redo(&self) -> Option<NextStep> {
        self.history.next_to_redo()
    }

    pub(crate) fn undo_latest(&mut self) -> Option<Step> {
        let step = self.history.undo_latest_metadata_step()?;
        self.replay(&step, Direction::Backward);
        Some(step)
    }

    pub(crate) fn undo_step(&mut self, id: StepId) -> Option<Step> {
        let step = self.history.undo_step(id)?;
        self.replay(&step, Direction::Backward);
        Some(step)
    }

    pub(crate) fn redo_latest(&mut self) -> Option<Step> {
        let step = self.history.redo_latest_metadata_step()?;
        self.replay(&step, Direction::Forward);
        Some(step)
    }

    pub(crate) fn record_outside(&mut self, step: OutsideStep) {
        self.history.record_outside(step);
    }

    pub(crate) fn note_outside_undone(&mut self, step: OutsideStep) {
        self.history.note_outside_undone(step);
    }

    pub(crate) fn note_outside_redone(&mut self, step: OutsideStep) {
        self.history.note_outside_redone(step);
    }

    pub(crate) fn forget_latest_outside(&mut self, step: OutsideStep) {
        self.history.forget_latest_outside(step);
    }

    pub(crate) fn continue_outside_history_of(&mut self, previous: &mut EditedPhotos) {
        self.history = std::mem::take(&mut previous.history).without_metadata_steps();
    }

    pub(crate) fn take_save_failures(&mut self) -> Vec<MetadataError> {
        self.store
            .take_save_failures()
            .into_iter()
            .map(|failure| MetadataError::Save {
                path: failure.photo,
                source: failure.source,
            })
            .collect()
    }

    pub(crate) fn wake_through(&mut self, waker: Waker) {
        self.background_reads.wake_through(waker.clone());
        self.background_opens.wake_through(waker.clone());
        self.store.wake_through(waker);
    }

    pub(crate) fn wait_for_saves(&mut self) {
        self.store.wait_for_saves();
    }

    pub(crate) fn fence_saves(&mut self) -> SaveFence {
        self.store.fence_saves()
    }

    pub(crate) fn save_wave(&mut self) -> Option<SaveWave> {
        self.store.save_wave()
    }

    fn replay(&mut self, step: &Step, direction: Direction) {
        for change in &step.changes {
            self.reopen_if_forgotten(change.photo);
            self.restore_side(change, direction);
            if let Some((before, after)) = &change.fields {
                let (expected, replacement) = direction.pick(after, before);
                if let Some(current) = self.unsaved_fields_mut(change.photo) {
                    replace_where_unchanged(current, expected, replacement);
                }
            }
            self.save(change.photo);
        }
    }

    fn reopen_if_forgotten(&mut self, photo: ImageId) {
        let Some(forgotten) = self.forgotten.get(&photo) else {
            return;
        };
        let (path, companion) = (forgotten.path.clone(), forgotten.companion.clone());
        if let Err(error) = self.open(photo, &path, companion.as_deref()) {
            eprintln!("metadata: {error}; the history step cannot reach it");
        }
    }

    fn restore_side(&mut self, change: &PhotoChange, direction: Direction) {
        let Some(open) = self.open.get_mut(&change.photo) else {
            return;
        };
        if let Some((before, after)) = &change.side.marks {
            let (expected, replacement) = direction.pick(after, before);
            let mut marks = marks_of(&open.metadata);
            replace_marks_where_unchanged(&mut marks, expected, replacement);
            set_marks(&mut open.metadata, &marks);
        }
        if let Some((before, after)) = &change.side.contact_info {
            let (expected, replacement) = direction.pick(after, before);
            if open.metadata.creator_contact_info == *expected {
                open.metadata.creator_contact_info.clone_from(replacement);
            }
        }
    }

    fn apply_templated(&mut self, write: TemplatedWrite) -> Option<PhotoChange> {
        let open = self.open.get_mut(&write.photo)?;
        self.fields_version += 1;
        let marks_before = marks_of(&open.metadata);
        let contact_before = open.metadata.creator_contact_info.clone();
        let fields_before = std::mem::replace(open.fields_mut(), write.fields.clone());
        let marks_after = Marks {
            orientation: marks_before.orientation,
            ..write.marks
        };
        set_marks(&mut open.metadata, &marks_after);
        open.metadata.creator_contact_info = write.contact_info.clone();
        let side = SideChange {
            marks: (marks_before != marks_after).then_some((marks_before, marks_after)),
            contact_info: (contact_before != write.contact_info)
                .then_some((contact_before, write.contact_info)),
        };
        let unchanged = fields_before == write.fields && side.changed_values() == 0;
        (!unchanged).then_some(PhotoChange {
            photo: write.photo,
            fields: Some((fields_before, write.fields)),
            side,
        })
    }

    fn apply_marks(&mut self, photo: ImageId, marks: Marks) -> Option<PhotoChange> {
        let open = self.open.get_mut(&photo)?;
        let before = marks_of(&open.metadata);
        if before == marks {
            return None;
        }
        set_marks(&mut open.metadata, &marks);
        Some(PhotoChange::of_marks(photo, before, marks))
    }

    fn apply_writes(&mut self, writes: Vec<(ImageId, MetadataFields)>) -> Vec<PhotoChange> {
        let mut changes = Vec::new();
        for (photo, after) in writes {
            let Some(current) = self.unsaved_fields_mut(photo) else {
                continue;
            };
            if *current == after {
                continue;
            }
            let before = std::mem::replace(current, after.clone());
            changes.push(PhotoChange::of_fields(photo, before, after));
        }
        changes
    }

    fn read_companion(&self, jpeg: &Path) -> Option<Companion> {
        let metadata = self.store.load(jpeg).ok()?;
        Some(Companion {
            path: jpeg.to_owned(),
            orientation: metadata.orientation,
        })
    }

    fn save(&mut self, photo: ImageId) {
        let Some(open) = self.open.get(&photo) else {
            return;
        };
        self.store.save(&open.path, open.metadata.clone());
        if let Some(companion) = &open.companion {
            self.store
                .save(&companion.path, companion.mirror_of(&open.metadata));
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Direction {
    Forward,
    Backward,
}

impl Direction {
    fn pick<'a, Value>(self, after: &'a Value, before: &'a Value) -> (&'a Value, &'a Value) {
        match self {
            Direction::Forward => (before, after),
            Direction::Backward => (after, before),
        }
    }
}

fn marks_of(metadata: &PhotoMetadata) -> Marks {
    Marks {
        rating: metadata.rating,
        label: metadata.label,
        tagged: metadata.tagged,
        orientation: metadata.orientation,
    }
}

fn set_marks(metadata: &mut PhotoMetadata, marks: &Marks) {
    metadata.rating = marks.rating;
    metadata.label = marks.label;
    metadata.tagged = marks.tagged;
    metadata.orientation = marks.orientation;
}

fn replace_marks_where_unchanged(current: &mut Marks, expected: &Marks, replacement: &Marks) {
    if current.rating == expected.rating {
        current.rating = replacement.rating;
    }
    if current.label == expected.label {
        current.label = replacement.label;
    }
    if current.tagged == expected.tagged {
        current.tagged = replacement.tagged;
    }
    if current.orientation == expected.orientation {
        current.orientation = replacement.orientation;
    }
}

pub(crate) struct TemplatedWrite {
    pub(crate) photo: ImageId,
    pub(crate) fields: MetadataFields,
    pub(crate) marks: Marks,
    pub(crate) contact_info: Option<String>,
}

fn count_changed_fields(changes: &[PhotoChange]) -> usize {
    changes
        .iter()
        .filter_map(|change| change.fields.as_ref())
        .flat_map(|(before, after)| changed_fields(before, after))
        .collect::<BTreeSet<_>>()
        .len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::ReadMetadata;
    use crate::metadata::history::KEPT_UNDO_STEPS;
    use crate::metadata::store::MemoryStore;

    const FIRST: ImageId = ImageId(1);
    const SECOND: ImageId = ImageId(2);
    const THIRD: ImageId = ImageId(3);

    fn three_photos() -> EditedPhotos {
        let mut photos = EditedPhotos::new(MemoryStore::default());
        for photo in [FIRST, SECOND, THIRD] {
            let path = PathBuf::from(format!("{}.NEF", photo.0));
            photos.open(photo, &path, None).unwrap();
        }
        photos
    }

    fn in_city(city: &str) -> MetadataFields {
        MetadataFields {
            city: Some(city.into()),
            ..MetadataFields::default()
        }
    }

    fn city_of(photos: &EditedPhotos, photo: ImageId) -> Option<&str> {
        photos.fields(photo).unwrap().city.as_deref()
    }

    #[test]
    fn one_write_to_several_photos_is_one_undo_step_restoring_each_exactly() {
        let mut photos = three_photos();
        let detailed = MetadataFields {
            headline: Some(String::new()),
            keywords: vec!["derby".into()],
            urgency: Some(3),
            ..MetadataFields::default()
        };
        photos.write(vec![(FIRST, detailed)]);
        photos.write(vec![(SECOND, in_city("Bonn"))]);
        let originals = [FIRST, SECOND, THIRD].map(|photo| photos.fields(photo).cloned());

        let pasted = [FIRST, SECOND, THIRD].map(|photo| (photo, in_city("Leipzig")));
        let written = photos.write(pasted.to_vec()).unwrap();
        photos.undo_latest();

        assert_eq!(written.photo_count, 3);
        assert_eq!(
            [FIRST, SECOND, THIRD].map(|photo| photos.fields(photo).cloned()),
            originals
        );
        photos.redo_latest();
        assert_eq!(city_of(&photos, THIRD), Some("Leipzig"));
    }

    #[test]
    fn undo_takes_back_edits_in_the_reverse_order_they_were_made() {
        let mut photos = three_photos();
        photos.write(vec![(FIRST, in_city("Bonn"))]);
        photos.write(vec![(SECOND, in_city("Kiel"))]);

        photos.undo_latest();

        assert_eq!(city_of(&photos, FIRST), Some("Bonn"));
        assert_eq!(city_of(&photos, SECOND), None);
        photos.undo_latest();
        assert_eq!(city_of(&photos, FIRST), None);
    }

    fn rated(rating: u8) -> Marks {
        Marks {
            rating: Rating(rating),
            ..Marks::default()
        }
    }

    #[test]
    fn marks_given_to_several_photos_are_one_undo_step() {
        let mut photos = three_photos();
        photos.write(vec![(FIRST, in_city("Bonn"))]);

        photos.save_marks(vec![(FIRST, rated(3)), (SECOND, rated(3))]);
        photos.undo_latest();

        let ratings = [FIRST, SECOND].map(|photo| photos.marks(photo).unwrap().rating);
        assert_eq!(ratings, [Rating(0), Rating(0)]);
        assert_eq!(city_of(&photos, FIRST), Some("Bonn"));
        photos.redo_latest();
        assert_eq!(photos.marks(SECOND).unwrap().rating, Rating(3));
    }

    #[test]
    fn undoing_older_marks_leaves_marks_set_since_alone() {
        let mut photos = three_photos();
        let rated_first = photos.save_marks(vec![(FIRST, rated(3))]).unwrap();
        let tagged = Marks {
            tagged: true,
            ..rated(3)
        };
        photos.save_marks(vec![(FIRST, tagged)]);

        photos.undo_step(rated_first);

        let marks = photos.marks(FIRST).unwrap();
        assert_eq!((marks.rating, marks.tagged), (Rating(0), true));
    }

    #[test]
    fn marks_already_set_are_no_undo_step() {
        let mut photos = three_photos();

        let step = photos.save_marks(vec![(FIRST, Marks::default())]);

        assert_eq!(step, None);
        assert!(photos.next_to_undo().is_none());
    }

    #[test]
    fn undo_reaches_a_file_operation_only_after_the_marks_set_since() {
        let mut photos = three_photos();
        photos.record_outside(OutsideStep::FileOperation);
        photos.save_marks(vec![(FIRST, rated(2))]);

        assert_eq!(photos.next_to_undo(), Some(NextStep::Metadata));
        photos.undo_latest();
        assert_eq!(
            photos.next_to_undo(),
            Some(NextStep::Outside(OutsideStep::FileOperation))
        );
    }

    #[test]
    fn reading_the_photos_again_keeps_file_operations_but_not_edits() {
        let mut photos = three_photos();
        photos.record_outside(OutsideStep::FileOperation);
        photos.save_marks(vec![(FIRST, rated(2))]);

        let mut reread = three_photos();
        reread.continue_outside_history_of(&mut photos);

        assert_eq!(
            reread.next_to_undo(),
            Some(NextStep::Outside(OutsideStep::FileOperation))
        );
        assert!(reread.undo_latest().is_none());
    }

    #[test]
    fn only_the_latest_steps_are_kept() {
        let mut photos = three_photos();
        for rating in 0..=KEPT_UNDO_STEPS {
            photos.save_marks(vec![(FIRST, rated(rating as u8 % 5 + 1))]);
        }

        let mut undone = 0;
        while photos.undo_latest().is_some() {
            undone += 1;
        }

        assert_eq!(undone, KEPT_UNDO_STEPS);
    }

    #[test]
    fn undoing_an_older_step_leaves_later_values_alone() {
        let mut photos = three_photos();
        let both = vec![(FIRST, in_city("Bonn")), (SECOND, in_city("Bonn"))];
        let pasted = photos.write(both).unwrap();
        photos.write(vec![(SECOND, in_city("Kiel"))]);

        photos.undo_step(pasted.step);

        assert_eq!(city_of(&photos, FIRST), None);
        assert_eq!(city_of(&photos, SECOND), Some("Kiel"));
    }

    #[test]
    fn a_new_edit_forgets_what_could_be_redone() {
        let mut photos = three_photos();
        photos.write(vec![(FIRST, in_city("Bonn"))]);
        photos.undo_latest();
        photos.write(vec![(SECOND, in_city("Kiel"))]);

        assert!(photos.redo_latest().is_none());
    }

    fn forgetting(photos: &mut EditedPhotos, forgotten: &[ImageId]) {
        for &photo in forgotten {
            photos.forget_what_was_read_of(photo);
        }
    }

    fn saved_city(photos: &EditedPhotos, photo: ImageId) -> Option<String> {
        let path = PathBuf::from(format!("{}.NEF", photo.0));
        photos.store.load(&path).unwrap().fields.city
    }

    #[test]
    fn undoing_an_edit_of_a_photo_forgotten_since_restores_it_and_its_sidecar() {
        let mut photos = three_photos();
        photos.write(vec![(FIRST, in_city("Bonn"))]);
        forgetting(&mut photos, &[FIRST]);

        let undone = photos.undo_latest();

        assert!(undone.is_some());
        assert_eq!(city_of(&photos, FIRST), None);
        assert_eq!(saved_city(&photos, FIRST), None);
    }

    #[test]
    fn undoing_a_batch_edit_restores_every_photo_even_those_forgotten_since() {
        let mut photos = three_photos();
        let pasted = [FIRST, SECOND, THIRD].map(|photo| (photo, in_city("Leipzig")));
        photos.write(pasted.to_vec());
        forgetting(&mut photos, &[SECOND, THIRD]);

        photos.undo_latest();

        for photo in [FIRST, SECOND, THIRD] {
            assert_eq!(city_of(&photos, photo), None);
            assert_eq!(saved_city(&photos, photo), None);
        }
    }

    #[test]
    fn redoing_an_edit_of_a_photo_forgotten_since_applies_it_again() {
        let mut photos = three_photos();
        photos.write(vec![(FIRST, in_city("Bonn")), (SECOND, in_city("Bonn"))]);
        photos.undo_latest();
        forgetting(&mut photos, &[FIRST, SECOND]);

        photos.redo_latest();

        for photo in [FIRST, SECOND] {
            assert_eq!(city_of(&photos, photo), Some("Bonn"));
            assert_eq!(saved_city(&photos, photo).as_deref(), Some("Bonn"));
        }
    }

    #[test]
    fn undoing_marks_of_a_photo_forgotten_since_restores_them() {
        let mut photos = three_photos();
        photos.save_marks(vec![(FIRST, rated(4)), (SECOND, rated(4))]);
        forgetting(&mut photos, &[FIRST]);

        photos.undo_latest();

        let ratings = [FIRST, SECOND].map(|photo| photos.marks(photo).unwrap().rating);
        assert_eq!(ratings, [Rating(0), Rating(0)]);
    }

    #[test]
    fn undoing_only_replaces_values_still_unchanged_in_a_photo_forgotten_since() {
        let mut photos = three_photos();
        let bonn = photos.write(vec![(FIRST, in_city("Bonn"))]).unwrap();
        photos.write(vec![(FIRST, in_city("Kiel"))]);
        forgetting(&mut photos, &[FIRST]);

        photos.undo_step(bonn.step);

        assert_eq!(city_of(&photos, FIRST), Some("Kiel"));
    }

    struct UnreadableStore;

    impl MetadataStore for UnreadableStore {
        fn load(&self, _: &Path) -> photorig_meta::Result<PhotoMetadata> {
            Err(MetaError::XmpParse("corrupt sidecar".into()))
        }

        fn save(&mut self, _: &Path, _: PhotoMetadata) {
            panic!("an unreadable photo must never be overwritten")
        }

        fn background_reader(&self) -> ReadMetadata {
            Box::new(|_| Err(MetaError::XmpParse("corrupt sidecar".into())))
        }
    }

    #[test]
    fn a_photo_that_could_not_be_read_is_never_written() {
        let mut photos = EditedPhotos::new(UnreadableStore);

        let opened = photos.open(FIRST, Path::new("a.NEF"), None);
        let written = photos.write(vec![(FIRST, in_city("Bonn"))]);
        photos.save_marks(vec![(
            FIRST,
            Marks {
                tagged: true,
                ..Marks::default()
            },
        )]);

        assert!(matches!(opened, Err(MetadataError::Load { .. })));
        assert_eq!(written, None);
    }

    struct PathRecordingStore {
        read_in_background: std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>>,
    }

    impl MetadataStore for PathRecordingStore {
        fn load(&self, _: &Path) -> photorig_meta::Result<PhotoMetadata> {
            Ok(PhotoMetadata::default())
        }

        fn save(&mut self, _: &Path, _: PhotoMetadata) {}

        fn background_reader(&self) -> ReadMetadata {
            let read_paths = self.read_in_background.clone();
            Box::new(move |path| {
                read_paths.lock().unwrap().push(path.to_owned());
                Ok(PhotoMetadata {
                    fields: in_city("Kiel"),
                    ..PhotoMetadata::default()
                })
            })
        }
    }

    #[test]
    fn only_photos_not_yet_in_memory_are_read_in_the_background() {
        let read_in_background = std::sync::Arc::default();
        let mut photos = EditedPhotos::new(PathRecordingStore {
            read_in_background: std::sync::Arc::clone(&read_in_background),
        });
        photos.open(FIRST, Path::new("1.NEF"), None).unwrap();
        photos.note_scanned_fields(SECOND, in_city("Bonn"));

        photos.read_in_background(
            [FIRST, SECOND, THIRD]
                .map(|photo| (photo, PathBuf::from(format!("{}.NEF", photo.0))))
                .to_vec(),
        );
        while photos.is_reading_in_background() {
            photos.take_background_reads();
        }

        assert_eq!(
            *read_in_background.lock().unwrap(),
            [PathBuf::from("3.NEF")]
        );
        let city_of = |photo| photos.searchable_fields(photo).unwrap().city.clone();
        assert_eq!(city_of(SECOND).as_deref(), Some("Bonn"));
        assert_eq!(city_of(THIRD).as_deref(), Some("Kiel"));
    }

    struct GatedStore {
        read_paths: std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>>,
        first_photo_is_being_read: std::sync::mpsc::Sender<()>,
        release_first_photo: std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<()>>>,
    }

    impl MetadataStore for GatedStore {
        fn load(&self, _: &Path) -> photorig_meta::Result<PhotoMetadata> {
            Ok(PhotoMetadata::default())
        }

        fn save(&mut self, _: &Path, _: PhotoMetadata) {}

        fn background_reader(&self) -> ReadMetadata {
            let read_paths = self.read_paths.clone();
            let started = self.first_photo_is_being_read.clone();
            let release = self.release_first_photo.clone();
            Box::new(move |path| {
                read_paths.lock().unwrap().push(path.to_owned());
                if path == Path::new("0.NEF") {
                    started.send(()).ok();
                    release.lock().unwrap().recv().ok();
                }
                Ok(PhotoMetadata::default())
            })
        }
    }

    #[test]
    fn starting_another_background_read_stops_the_earlier_one() {
        let read_paths = std::sync::Arc::default();
        let (started, first_photo_is_being_read) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let mut photos = EditedPhotos::new(GatedStore {
            read_paths: std::sync::Arc::clone(&read_paths),
            first_photo_is_being_read: started,
            release_first_photo: std::sync::Arc::new(std::sync::Mutex::new(released)),
        });
        let listed = |range: std::ops::Range<u64>| -> Vec<(ImageId, PathBuf)> {
            range
                .map(|index| (ImageId(index), PathBuf::from(format!("{index}.NEF"))))
                .collect()
        };
        photos.read_in_background(listed(0..1000));
        first_photo_is_being_read
            .recv_timeout(std::time::Duration::from_secs(30))
            .unwrap();

        photos.read_in_background(listed(5000..5001));
        release.send(()).unwrap();
        while photos.is_reading_in_background() {
            photos.take_background_reads();
        }

        let mut read = read_paths.lock().unwrap().clone();
        read.sort();
        assert_eq!(read, [PathBuf::from("0.NEF"), PathBuf::from("5000.NEF")]);
        assert!(photos.searchable_fields(ImageId(5000)).is_some());
        assert!(photos.searchable_fields(ImageId(999)).is_none());
    }

    #[test]
    fn the_search_text_follows_writes_undo_and_redo_of_an_open_photo() {
        let mut photos = three_photos();
        assert_eq!(photos.search_text(FIRST), "");

        photos.write(vec![(FIRST, in_city("Göteborg"))]);
        let written = photos.search_text(FIRST).to_owned();
        photos.undo_latest();
        let undone = photos.search_text(FIRST).to_owned();
        photos.redo_latest();

        assert_eq!(written, "göteborg");
        assert_eq!(undone, "");
        assert_eq!(photos.search_text(FIRST), "göteborg");
    }

    #[test]
    fn the_search_text_follows_unsaved_edits_of_an_open_photo() {
        let mut photos = three_photos();
        photos.unsaved_fields_mut(FIRST).unwrap().city = Some("Bonn".into());
        let first = photos.search_text(FIRST).to_owned();
        photos.unsaved_fields_mut(FIRST).unwrap().city = Some("Kiel".into());

        assert_eq!(first, "bonn");
        assert_eq!(photos.search_text(FIRST), "kiel");
    }

    #[test]
    fn the_search_text_of_a_photo_read_in_the_background_is_lowercase() {
        let mut photos = EditedPhotos::new(PathRecordingStore {
            read_in_background: std::sync::Arc::default(),
        });

        photos.read_in_background(vec![(FIRST, PathBuf::from("1.NEF"))]);
        while photos.is_reading_in_background() {
            photos.take_background_reads();
        }

        assert_eq!(photos.search_text(FIRST), "kiel");
    }

    #[test]
    fn the_fields_version_moves_whenever_what_find_searches_changes() {
        let mut photos = EditedPhotos::new(MemoryStore::default());
        let mut versions = vec![photos.fields_version()];
        let mut changed_since_last_look = |photos: &EditedPhotos| {
            let version = photos.fields_version();
            let changed = versions.last() != Some(&version);
            versions.push(version);
            changed
        };

        photos.open(FIRST, Path::new("1.NEF"), None).unwrap();
        assert!(changed_since_last_look(&photos), "opening");
        photos.unsaved_fields_mut(FIRST).unwrap().city = Some("Bonn".into());
        assert!(changed_since_last_look(&photos), "unsaved edit");
        photos.write(vec![(FIRST, in_city("Kiel"))]);
        assert!(changed_since_last_look(&photos), "write");
        photos.undo_latest();
        assert!(changed_since_last_look(&photos), "undo");
        photos.redo_latest();
        assert!(changed_since_last_look(&photos), "redo");
        photos.adopt_date_created(FIRST, Some("2026-12-01".into()));
        assert!(changed_since_last_look(&photos), "date created");
        photos.note_scanned_fields(SECOND, in_city("Bonn"));
        assert!(changed_since_last_look(&photos), "scan");
        photos.forget_what_was_read_of(FIRST);
        assert!(changed_since_last_look(&photos), "forgetting");
        photos.take_searchable_fields(SECOND);
        assert!(changed_since_last_look(&photos), "taking");
    }

    #[test]
    fn the_fields_version_stays_while_nothing_searchable_changes() {
        let mut photos = three_photos();
        let before = photos.fields_version();

        photos.fields(FIRST);
        photos.search_text(FIRST);
        photos.searchable_fields(SECOND);
        photos.save_marks(vec![(
            FIRST,
            Marks {
                tagged: true,
                ..Marks::default()
            },
        )]);

        assert_eq!(photos.fields_version(), before);
    }

    #[test]
    fn photos_read_in_the_background_move_the_fields_version() {
        let mut photos = EditedPhotos::new(PathRecordingStore {
            read_in_background: std::sync::Arc::default(),
        });
        let before = photos.fields_version();

        photos.read_in_background(vec![(FIRST, PathBuf::from("1.NEF"))]);
        while photos.is_reading_in_background() {
            photos.take_background_reads();
        }

        assert_ne!(photos.fields_version(), before);
    }
}
