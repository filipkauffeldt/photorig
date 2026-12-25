use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use photorig_core::{ColorLabel, ImageId, ImageRecord, MetadataFields, Orientation, Rating};
use photorig_meta::{CropStatement, MetaError, MetadataChange, MetadataPart, PhotoMetadata};
use rune::Waker;

use super::background_open::{
    OpenRead, OpenRequest, OpenWanted, OpeningSeveral, open_each_in_background, open_worker,
};
use super::background_read::{BackgroundRead, FieldsRead, read_fields_in_background};
use super::field::{Field, search_text_of};
use super::halves::{HalvesRead, JoinReader, newcomer_of};
use super::history::{
    Direction, FileChange, History, NextStep, OutsideStep, PhotoChange, Step, StepId,
};
use super::store::{MemoryStore, MetadataStore, SaveFence, SaveWave, TurnedFile};
use super::unsaved::{SaveCheck, UnsavedChanges};
use crate::crop_picture::framing_cut_into;
use crate::inbox::Inbox;
use crate::latest_request_worker::LatestRequestWorker;
use crate::work_gate::WorkGate;

#[derive(Debug, thiserror::Error)]
pub(crate) enum MetadataError {
    #[error("could not read the metadata of {path}")]
    Load { path: PathBuf, source: MetaError },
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

impl Marks {
    pub(crate) fn of(metadata: &PhotoMetadata) -> Self {
        Self {
            rating: metadata.rating,
            label: metadata.label,
            tagged: metadata.tagged,
            orientation: metadata.orientation,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkEdit {
    Rating(Rating),
    Label(Option<ColorLabel>),
    Tagged(bool),
    Orientation(Option<Orientation>),
    Crop(CropStatement),
}

impl MarkEdit {
    // A rating or label that is shown as none may hold a value we cannot model; setting none
    // again keeps it.
    fn apply_to(self, metadata: &mut PhotoMetadata) {
        match self {
            MarkEdit::Rating(rating) if rating != metadata.rating => metadata.set_rating(rating),
            MarkEdit::Label(label) if label != metadata.label => metadata.set_label(label),
            MarkEdit::Rating(_) | MarkEdit::Label(_) => {}
            MarkEdit::Tagged(tagged) => metadata.tagged = tagged,
            MarkEdit::Orientation(orientation) => metadata.orientation = orientation,
            MarkEdit::Crop(crop) => metadata.crop = crop,
        }
    }
}

pub(super) struct Companion {
    pub(super) path: PathBuf,
    pub(super) metadata: PhotoMetadata,
    pub(super) is_cut_by_the_camera: bool,
}

impl Companion {
    // An unreadable JPEG is taken to hold what its raw holds, so an edit still tries to reach it.
    pub(super) fn read(
        jpeg: PathBuf,
        raw_path: &Path,
        raw: &PhotoMetadata,
        read: impl FnOnce(&Path) -> photorig_meta::Result<PhotoMetadata>,
    ) -> Self {
        let metadata = read(&jpeg).unwrap_or_else(|_| raw.clone());
        Self {
            is_cut_by_the_camera: framing_cut_into(&jpeg, raw_path).is_some(),
            path: jpeg,
            metadata,
        }
    }

    // why: a crop is a part of the raw's frame, which a JPEG the camera cut does not show
    fn part_it_takes(&self, change: MetadataChange) -> MetadataChange {
        match self.is_cut_by_the_camera {
            true => change.without(MetadataPart::Crop),
            false => change,
        }
    }
}

struct OpenPhoto {
    path: PathBuf,
    companion: Option<Companion>,
    metadata: PhotoMetadata,
    fields_before_typing: Option<MetadataFields>,
    search_text: OnceLock<String>,
}

impl OpenPhoto {
    fn search_text(&self) -> &str {
        self.search_text
            .get_or_init(|| search_text_of(&self.metadata.fields))
    }

    // Without what is being typed.
    fn committed(&self) -> PhotoMetadata {
        let mut committed = self.metadata.clone();
        if let Some(before_typing) = &self.fields_before_typing {
            committed.fields.clone_from(before_typing);
        }
        committed
    }

    // Takes on another file's values, keeping what is being typed on top of them.
    fn show_over(&mut self, metadata: PhotoMetadata) {
        let typed = MetadataChange::between(&self.committed(), &self.metadata);
        if let Some(before_typing) = &mut self.fields_before_typing {
            before_typing.clone_from(&metadata.fields);
        }
        self.metadata = metadata;
        typed.apply_to(&mut self.metadata);
        self.search_text = OnceLock::new();
    }

    fn fields_mut(&mut self) -> &mut MetadataFields {
        self.search_text = OnceLock::new();
        &mut self.metadata.fields
    }

    fn apply(&mut self, change: &MetadataChange) -> FileChange {
        if let Some(before_typing) = &mut self.fields_before_typing {
            let mut held = PhotoMetadata {
                fields: std::mem::take(before_typing),
                ..PhotoMetadata::default()
            };
            change.apply_to(&mut held);
            *before_typing = held.fields;
        }
        self.search_text = OnceLock::new();
        FileChange::applying(change, &mut self.metadata)
    }
}

#[derive(Clone)]
struct PhotoPaths {
    path: PathBuf,
    companion: Option<PathBuf>,
}

impl PhotoPaths {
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
    forgotten: HashMap<ImageId, PhotoPaths>,
    renamed: HashMap<ImageId, PhotoPaths>,
    scanned: HashMap<ImageId, ScannedText>,
    reading_in_background: HashSet<ImageId>,
    awaiting_scan: HashSet<ImageId>,
    kept_as_captionless: Option<ImageId>,
    captions_to_look_at: bool,
    background_read: Option<BackgroundRead>,
    background_reads: Inbox<Vec<FieldsRead>>,
    background_opens: Inbox<OpenRead>,
    open_worker: LatestRequestWorker<OpenRequest>,
    open_generation: u64,
    open_gate: WorkGate,
    fields_version: u64,
    unsaved_revision_seen: u64,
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
            renamed: HashMap::new(),
            scanned: HashMap::new(),
            reading_in_background: HashSet::new(),
            awaiting_scan: HashSet::new(),
            kept_as_captionless: None,
            captions_to_look_at: false,
            background_read: None,
            background_reads: Inbox::default(),
            open_worker: open_worker(background_opens.post()),
            background_opens,
            open_generation: 0,
            open_gate: WorkGate::default(),
            fields_version: 0,
            unsaved_revision_seen: 0,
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
        let companion = companion.map(|jpeg| {
            Companion::read(jpeg.to_owned(), path, &metadata, |jpeg| {
                self.store.load(jpeg)
            })
        });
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
    pub(crate) fn background_reads_at_the_gate(&self) -> usize {
        self.open_gate.arrivals()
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
            let companion_read = read.companion.as_ref().map(|jpeg| jpeg.path.as_path());
            if let Some(now) = self.renamed_since(read.photo, &read.path, companion_read) {
                match self.open(read.photo, &now.path, now.companion.as_deref()) {
                    Ok(()) => opened.push(read.photo),
                    Err(error) => failures.push(error),
                }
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

    // A second half landing adds a file without moving the first.
    fn renamed_since(
        &self,
        photo: ImageId,
        path_read: &Path,
        companion_read: Option<&Path>,
    ) -> Option<PhotoPaths> {
        self.renamed
            .get(&photo)
            .filter(|now| now.path != path_read || now.companion.as_deref() != companion_read)
            .cloned()
    }

    pub(crate) fn join_reader(&self) -> JoinReader {
        let read = self.store.reader_after_queued_saves();
        let gate = self.open_gate.clone();
        Arc::new(move |photo| {
            let metadata = read(photo);
            gate.wait_while_held();
            metadata
        })
    }

    // The half that was there first holds what the user did: it is written to the other, never
    // the other way round. `photo` is the listed photo that showed the first half alone. Returns
    // what the grid is to show of a photo that is not open, which the join leaves closed.
    pub(crate) fn join_halves(
        &mut self,
        photo: Option<ImageId>,
        partner: &Path,
        pair: &ImageRecord,
        read: Option<HalvesRead>,
    ) -> Result<Option<PhotoMetadata>, MetadataError> {
        // A HEIF shares its raw's sidecar, so there is nothing to write.
        let (Some(newcomer), Some(read)) = (newcomer_of(pair, partner), read) else {
            if let Some(photo) = photo {
                self.follow_rename(photo, &pair.path, None);
            }
            return Ok(None);
        };
        let was_the_raw_alone = partner == pair.path;
        let held_open = photo.and_then(|photo| self.open.get(&photo).map(OpenPhoto::committed));
        let held = match held_open {
            Some(held) => held,
            None => read.held.map_err(|source| MetadataError::Load {
                path: partner.to_owned(),
                source,
            })?,
        };
        let edited = photo.map_or_else(BTreeSet::new, |photo| self.history.parts_edited(photo));
        // An unreadable file is still written to, so that the failure is reported and retried.
        let found = read.found.unwrap_or_default();
        // What only the camera wrote was not set by anyone: the other file keeps its own.
        let filled_before = match read.held_is_the_cameras_jpeg {
            true => &PhotoMetadata::default(),
            false => &held,
        };
        let mut carried = carried_over(&held, filled_before, &found, &edited);
        if was_the_raw_alone {
            carried = carried.without(MetadataPart::Orientation);
        }
        // why: each half's crop is a part of its own picture, so it is carried neither way
        if read.jpeg_is_cut_by_the_camera {
            carried = carried.without(MetadataPart::Crop);
        }
        let mut written = found;
        carried.apply_to(&mut written);
        save_if_changed(self.store.as_mut(), newcomer, carried);
        let of_the_pair = match was_the_raw_alone {
            true => held,
            false => written.clone(),
        };
        let Some(photo) = photo else {
            return Ok(Some(of_the_pair));
        };
        self.history.give_to_both_halves(photo, was_the_raw_alone);
        if self.open.contains_key(&photo) {
            let is_cut = read.jpeg_is_cut_by_the_camera;
            self.show_as_a_pair(photo, pair, partner, written, is_cut);
            return Ok(None);
        }
        self.follow_the_join_of_a_closed_photo(photo, pair);
        Ok(Some(of_the_pair))
    }

    fn follow_the_join_of_a_closed_photo(&mut self, photo: ImageId, pair: &ImageRecord) {
        let companion = pair.companion_with_own_metadata();
        self.follow_rename(photo, &pair.path, companion);
        if let Some(forgotten) = self.forgotten.get_mut(&photo) {
            forgotten.companion = companion.map(Path::to_owned);
        }
    }

    fn show_as_a_pair(
        &mut self,
        photo: ImageId,
        pair: &ImageRecord,
        partner: &Path,
        of_the_newcomer: PhotoMetadata,
        is_cut_by_the_camera: bool,
    ) {
        let Some(open) = self.open.get_mut(&photo) else {
            return;
        };
        self.fields_version += 1;
        self.scanned.remove(&photo);
        let Some(companion) = pair.companion_with_own_metadata() else {
            return;
        };
        if partner == pair.path {
            open.companion = Some(Companion {
                path: companion.to_owned(),
                metadata: of_the_newcomer,
                is_cut_by_the_camera,
            });
            return;
        }
        open.companion = Some(Companion {
            path: partner.to_owned(),
            metadata: open.committed(),
            is_cut_by_the_camera,
        });
        open.path.clone_from(&pair.path);
        open.show_over(of_the_newcomer);
    }

    pub(crate) fn follow_rename(&mut self, photo: ImageId, path: &Path, companion: Option<&Path>) {
        let renamed = PhotoPaths {
            path: path.to_owned(),
            companion: companion.map(Path::to_owned),
        };
        if let Some(open) = self.open.get_mut(&photo) {
            open.path.clone_from(&renamed.path);
            if let (Some(held), Some(now)) = (&mut open.companion, &renamed.companion) {
                held.path.clone_from(now);
            }
        }
        if let Some(forgotten) = self.forgotten.get_mut(&photo) {
            forgotten.path.clone_from(&renamed.path);
            if forgotten.companion.is_some() {
                forgotten.companion.clone_from(&renamed.companion);
            }
        }
        self.renamed.insert(photo, renamed);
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
                fields_before_typing: None,
                search_text: OnceLock::new(),
            },
        );
    }

    pub(crate) fn forget_what_was_read_of(&mut self, photo: ImageId) {
        if let Some(open) = self.open.remove(&photo) {
            self.forgotten.insert(photo, PhotoPaths::of(open));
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

    pub(crate) fn expect_a_scan_of(&mut self, photos: impl IntoIterator<Item = ImageId>) {
        self.awaiting_scan.extend(photos);
    }

    pub(crate) fn note_scanned(&mut self, photos: &[ImageId]) {
        for photo in photos {
            self.awaiting_scan.remove(photo);
        }
    }

    pub(crate) fn awaits_a_scan_of(&self, photo: ImageId) -> bool {
        self.awaiting_scan.contains(&photo)
    }

    pub(crate) fn is_captionless(&self, photo: ImageId) -> bool {
        if self.kept_as_captionless == Some(photo) {
            return true;
        }
        match self.searchable_fields(photo) {
            Some(fields) => fields
                .description
                .as_deref()
                .is_none_or(|caption| caption.trim().is_empty()),
            None => !self.awaiting_scan.contains(&photo),
        }
    }

    pub(crate) fn keep_as_captionless(&mut self, photo: Option<ImageId>) {
        self.kept_as_captionless = photo;
    }

    pub(crate) fn look_at_captions_again(&mut self) {
        self.captions_to_look_at = true;
    }

    pub(crate) fn take_caption_news(&mut self) -> bool {
        std::mem::take(&mut self.captions_to_look_at)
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

    pub(crate) fn crop(&self, photo: ImageId) -> Option<CropStatement> {
        self.open.get(&photo).map(|open| open.metadata.crop)
    }

    pub(crate) fn save_marks(&mut self, marked: Vec<(ImageId, MarkEdit)>) -> Option<StepId> {
        let changes: Vec<PhotoChange> = marked
            .into_iter()
            .filter_map(|(photo, mark)| {
                self.edit_and_save(photo, |metadata| mark.apply_to(metadata))
            })
            .collect();
        (!changes.is_empty()).then(|| self.history.record(changes))
    }

    pub(crate) fn adopt_date_created(
        &mut self,
        photo: ImageId,
        of_primary: Option<String>,
        of_companion: Option<Option<String>>,
    ) {
        let Some(open) = self.open.get_mut(&photo) else {
            return;
        };
        self.fields_version += 1;
        let is_typing_a_date = (open.fields_before_typing.as_ref())
            .is_some_and(|before| before.date_created != open.metadata.fields.date_created);
        if let Some(before_typing) = &mut open.fields_before_typing {
            before_typing.date_created.clone_from(&of_primary);
        }
        if !is_typing_a_date {
            open.fields_mut().date_created = of_primary;
        }
        if let (Some(companion), Some(date_created)) = (&mut open.companion, of_companion) {
            companion.metadata.fields.date_created = date_created;
        }
    }

    pub(crate) fn unsaved_fields_mut(&mut self, photo: ImageId) -> Option<&mut MetadataFields> {
        let open = self.open.get_mut(&photo)?;
        self.fields_version += 1;
        open.fields_before_typing
            .get_or_insert_with(|| open.metadata.fields.clone());
        Some(open.fields_mut())
    }

    pub(crate) fn show_held_changes_again(&mut self) {
        self.store.wait_for_saves();
        let unsaved = self.store.unsaved();
        for open in self.open.values_mut() {
            if let Some(change) = unsaved.held_change_of(&open.path) {
                open.apply(&change);
                self.fields_version += 1;
            }
            if let Some(companion) = &mut open.companion
                && let Some(change) = unsaved.held_change_of(&companion.path)
            {
                change.apply_to(&mut companion.metadata);
            }
        }
    }

    pub(crate) fn typed_into(&self, photo: ImageId) -> Option<MetadataChange> {
        let open = self.open.get(&photo)?;
        let holding = |fields: &MetadataFields| PhotoMetadata {
            fields: fields.clone(),
            ..PhotoMetadata::default()
        };
        let before_typing = holding(open.fields_before_typing.as_ref()?);
        Some(MetadataChange::between(
            &before_typing,
            &holding(&open.metadata.fields),
        ))
    }

    pub(crate) fn type_again(&mut self, photo: ImageId, typed: &MetadataChange) {
        let Some(fields) = self.unsaved_fields_mut(photo) else {
            return;
        };
        let mut retyped = PhotoMetadata {
            fields: std::mem::take(fields),
            ..PhotoMetadata::default()
        };
        typed.apply_to(&mut retyped);
        *fields = retyped.fields;
    }

    pub(crate) fn commit_unsaved_fields(&mut self, photo: ImageId) -> bool {
        let Some(open) = self.open.get_mut(&photo) else {
            return false;
        };
        let Some(before_typing) = open.fields_before_typing.take() else {
            return false;
        };
        let typed = std::mem::replace(open.fields_mut(), before_typing);
        let Some(change) = self.edit_and_save(photo, |metadata| metadata.fields = typed) else {
            return false;
        };
        self.history.record(vec![change]);
        true
    }

    pub(crate) fn write(&mut self, writes: Vec<(ImageId, MetadataFields)>) -> Option<Written> {
        let changes: Vec<PhotoChange> = writes
            .into_iter()
            .filter_map(|(photo, fields)| {
                self.edit_and_save(photo, |metadata| metadata.fields = fields)
            })
            .collect();
        self.record_written(changes)
    }

    pub(crate) fn contact_info(&self, photo: ImageId) -> Option<Option<String>> {
        let metadata = &self.open.get(&photo)?.metadata;
        Some(metadata.unshown_contact_info.clone())
    }

    pub(crate) fn write_templated(&mut self, writes: Vec<TemplatedWrite>) -> Option<Written> {
        let changes: Vec<PhotoChange> = writes
            .into_iter()
            .filter_map(|write| {
                self.edit_and_save(write.photo, |metadata| {
                    metadata.fields = write.fields;
                    MarkEdit::Rating(write.marks.rating).apply_to(metadata);
                    MarkEdit::Label(write.marks.label).apply_to(metadata);
                    metadata.tagged = write.marks.tagged;
                    metadata.unshown_contact_info = write.contact_info;
                })
            })
            .collect();
        self.record_written(changes)
    }

    fn record_written(&mut self, changes: Vec<PhotoChange>) -> Option<Written> {
        if changes.is_empty() {
            return None;
        }
        let field_count = count_changed_fields(&changes);
        let photo_count = changes.len();
        Some(Written {
            step: self.history.record(changes),
            field_count,
            photo_count,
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

    pub(crate) fn note_outside_partly_undone(&mut self, step: OutsideStep) {
        self.history.note_outside_partly_undone(step);
    }

    pub(crate) fn note_outside_partly_redone(&mut self, step: OutsideStep) {
        self.history.note_outside_partly_redone(step);
    }

    pub(crate) fn forget_next_outside_redo(&mut self, step: OutsideStep) {
        self.history.forget_next_outside_redo(step);
    }

    pub(crate) fn continue_outside_history_of(&mut self, previous: &mut EditedPhotos) {
        self.history = std::mem::take(&mut previous.history).keeping_only_file_operations();
    }

    pub(crate) fn unsaved(&self) -> UnsavedChanges {
        self.store.unsaved()
    }

    pub(crate) fn retry_unsaved_then_check(&mut self) -> SaveCheck {
        self.store.retry_unsaved();
        SaveCheck::after(self.store.fence_saves(), self.store.unsaved())
    }

    pub(crate) fn retry_unsaved(&mut self) {
        self.store.retry_unsaved();
    }

    pub(crate) fn discard_unsaved(&mut self, asked: Vec<(PathBuf, MetadataChange)>) {
        self.store.discard_unsaved(asked);
    }

    // A step of a photo whose changes are discarded may hold a value its file never had.
    pub(crate) fn forget_history_of(&mut self, photos: &HashSet<ImageId>) {
        self.history.forget_photos(photos);
    }

    pub(crate) fn hold_saves(&mut self, files: Vec<PathBuf>) {
        self.store.hold(files);
    }

    pub(crate) fn release_saves(&mut self, moves: Vec<(PathBuf, PathBuf)>, deleted: Vec<PathBuf>) {
        self.stop_writing_to(&deleted);
        self.store.release(moves, deleted);
    }

    fn stop_writing_to(&mut self, files: &[PathBuf]) {
        let gone: HashSet<&Path> = files.iter().map(PathBuf::as_path).collect();
        self.open
            .retain(|_, open| !gone.contains(open.path.as_path()));
        self.forgotten
            .retain(|_, forgotten| !gone.contains(forgotten.path.as_path()));
        for open in self.open.values_mut() {
            open.companion
                .take_if(|companion| gone.contains(companion.path.as_path()));
        }
        for forgotten in self.forgotten.values_mut() {
            forgotten
                .companion
                .take_if(|companion| gone.contains(companion.as_path()));
        }
    }

    pub(crate) fn take_unsaved_news(&mut self) -> bool {
        let revision = self.store.unsaved().revision();
        std::mem::replace(&mut self.unsaved_revision_seen, revision) != revision
    }

    pub(crate) fn take_turned_files(&mut self) -> Vec<TurnedFile> {
        self.store.take_turned_files()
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
            let Some(open) = self.open.get_mut(&change.photo) else {
                continue;
            };
            let primary = change.primary.replay(direction, &open.metadata);
            self.fields_version += u64::from(primary.changes_fields());
            self.captions_to_look_at |= primary.parts().any(is_the_caption);
            open.apply(&primary);
            save_if_changed(self.store.as_mut(), &open.path, primary);
            if let (Some(file), Some(companion)) = (&change.companion, &mut open.companion) {
                let restored = file.replay(direction, &companion.metadata);
                restored.apply_to(&mut companion.metadata);
                save_if_changed(self.store.as_mut(), &companion.path, restored);
            }
        }
    }

    fn reopen_if_forgotten(&mut self, photo: ImageId) {
        let Some(forgotten) = self.forgotten.get(&photo).cloned() else {
            return;
        };
        self.store.wait_for_saves();
        if let Err(error) = self.open(photo, &forgotten.path, forgotten.companion.as_deref()) {
            eprintln!("metadata: {error}; the history step cannot reach it");
        }
    }

    fn edit_and_save(
        &mut self,
        photo: ImageId,
        edit: impl FnOnce(&mut PhotoMetadata),
    ) -> Option<PhotoChange> {
        let open = self.open.get_mut(&photo)?;
        let mut edited = open.metadata.clone();
        edit(&mut edited);
        let change = MetadataChange::between(&open.metadata, &edited);
        if change.is_empty() {
            return None;
        }
        self.fields_version += u64::from(change.changes_fields());
        let primary = open.apply(&change);
        self.captions_to_look_at |= primary.parts().any(is_the_caption);
        let for_companion = change.clone().without(MetadataPart::Orientation);
        save_if_changed(self.store.as_mut(), &open.path, change);
        let companion = open.companion.as_mut().map(|companion| {
            let for_companion = companion.part_it_takes(for_companion);
            let file = FileChange::applying(&for_companion, &mut companion.metadata);
            save_if_changed(self.store.as_mut(), &companion.path, for_companion);
            file
        });
        Some(PhotoChange {
            photo,
            primary,
            companion,
        })
    }
}

// What the first half shows, over whatever the other file holds. Only the parts filled before the
// join or edited by the user are carried, so that an emptied one is emptied there too.
fn carried_over(
    held: &PhotoMetadata,
    filled_before: &PhotoMetadata,
    found: &PhotoMetadata,
    edited: &BTreeSet<MetadataPart>,
) -> MetadataChange {
    let filled: BTreeSet<MetadataPart> =
        MetadataChange::between(&PhotoMetadata::default(), filled_before)
            .parts()
            .collect();
    let differing = MetadataChange::between(found, held);
    let left_alone: Vec<MetadataPart> = differing
        .parts()
        .filter(|part| !filled.contains(part) && !edited.contains(part))
        .collect();
    left_alone
        .into_iter()
        .fold(differing, MetadataChange::without)
}

fn is_the_caption(part: MetadataPart) -> bool {
    part == MetadataPart::Field(Field::Description)
}

fn save_if_changed(store: &mut dyn MetadataStore, path: &Path, change: MetadataChange) {
    if !change.is_empty() {
        store.save(path, change);
    }
}

pub(crate) struct TemplatedWrite {
    pub(crate) photo: ImageId,
    pub(crate) fields: MetadataFields,
    pub(crate) marks: Marks,
    pub(crate) contact_info: Option<String>,
}

fn count_changed_fields(changes: &[PhotoChange]) -> usize {
    let fields: BTreeSet<MetadataPart> = changes
        .iter()
        .flat_map(|change| change.primary.parts())
        .filter(|part| matches!(part, MetadataPart::Field(_)))
        .collect();
    let values_beside_the_fields = changes
        .iter()
        .flat_map(|change| change.primary.parts())
        .filter(|part| {
            matches!(
                part,
                MetadataPart::Rating
                    | MetadataPart::Label
                    | MetadataPart::Tagged
                    | MetadataPart::CreatorContactInfo
            )
        })
        .count();
    fields.len() + values_beside_the_fields
}

#[cfg(test)]
mod tests {
    use photorig_meta::{read_photo_metadata, write_metadata_change};

    use super::*;
    use crate::crop_picture::tests::framed_pair;
    use crate::facts::tests::{
        FRAMED_IN_THE_MIDDLE, dng_stating_only_its_orientation, jpeg_taken_with,
    };
    use crate::metadata::ReadMetadata;
    use crate::metadata::history::KEPT_UNDO_STEPS;
    use crate::metadata::store::{MemoryStore, SidecarStore};

    const FIRST: ImageId = ImageId(1);
    const SECOND: ImageId = ImageId(2);
    const THIRD: ImageId = ImageId(3);

    #[test]
    fn what_is_being_typed_survives_the_raw_landing_beside_its_jpeg() {
        let mut photos = EditedPhotos::new(MemoryStore::default());
        photos.open(FIRST, Path::new("a.JPG"), None).unwrap();
        photos.unsaved_fields_mut(FIRST).unwrap().description = Some("Kickoff".to_owned());
        let pair = ImageRecord {
            companion: Some(PathBuf::from("a.JPG")),
            ..crate::state::tests::record_named("a.NEF")
        };

        let read = HalvesRead::of(Path::new("a.JPG"), false, &pair, &photos.join_reader());

        photos
            .join_halves(Some(FIRST), Path::new("a.JPG"), &pair, read)
            .unwrap();
        photos.commit_unsaved_fields(FIRST);

        let saved = photos.store.load(Path::new("a.NEF")).unwrap();
        assert_eq!(saved.fields.description.as_deref(), Some("Kickoff"));
    }

    #[test]
    fn joining_a_dng_and_its_jpeg_writes_into_the_dng_only_what_it_lacks() {
        let folder = tempfile::tempdir().unwrap();
        let (dng, jpeg) = (folder.path().join("a.DNG"), folder.path().join("a.JPG"));
        std::fs::write(&dng, dng_stating_only_its_orientation(6)).unwrap();
        std::fs::write(&jpeg, jpeg_taken_with("Z 6", "2026:12:01 10:00:00", 6)).unwrap();
        let templated = MetadataChange::of_rating(Rating::new(3).unwrap());
        for file in [&dng, &jpeg] {
            write_metadata_change(file, &templated).unwrap();
        }
        let pair = ImageRecord {
            companion: Some(jpeg.clone()),
            ..crate::state::tests::record_named(&dng.to_string_lossy())
        };
        let join_from = |partner: &Path| {
            let mut photos = EditedPhotos::new(SidecarStore::new());
            let read = HalvesRead::of(partner, false, &pair, &photos.join_reader());
            photos.join_halves(None, partner, &pair, read).unwrap();
            photos.wait_for_saves();
        };
        let held_before = std::fs::read(&dng).unwrap();

        join_from(&jpeg);
        join_from(&dng);

        assert_eq!(std::fs::read(&dng).unwrap(), held_before);

        let tagged = PhotoMetadata {
            tagged: true,
            ..PhotoMetadata::default()
        };
        let tag = MetadataChange::between(&PhotoMetadata::default(), &tagged);
        write_metadata_change(&jpeg, &tag).unwrap();
        join_from(&jpeg);
        let written_once = std::fs::read(&dng).unwrap();
        join_from(&jpeg);

        assert!(read_photo_metadata(&dng).unwrap().tagged);
        assert_ne!(written_once, held_before);
        assert_eq!(std::fs::read(&dng).unwrap(), written_once);
    }

    #[test]
    fn a_join_carries_no_crop_between_a_raw_and_the_jpeg_the_camera_cut() {
        let folder = tempfile::tempdir().unwrap();
        let [raw, jpeg] = framed_pair(folder.path());
        let cropped = PhotoMetadata {
            crop: CropStatement::Cropped(FRAMED_IN_THE_MIDDLE),
            ..PhotoMetadata::default()
        };
        let crop = MetadataChange::between(&PhotoMetadata::default(), &cropped);
        write_metadata_change(&raw, &crop).unwrap();
        let pair = ImageRecord {
            companion: Some(jpeg.clone()),
            ..crate::state::tests::record_named(&raw.to_string_lossy())
        };
        let mut photos = EditedPhotos::new(SidecarStore::new());
        let read = HalvesRead::of(&raw, false, &pair, &photos.join_reader());

        photos.join_halves(None, &raw, &pair, read).unwrap();
        photos.wait_for_saves();

        let of_the_jpeg = read_photo_metadata(&jpeg).unwrap().crop;
        assert_eq!(of_the_jpeg, CropStatement::Unstated);
    }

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

    fn rated(rating: u8) -> MarkEdit {
        MarkEdit::Rating(Rating::new(rating).unwrap())
    }

    #[test]
    fn marks_given_to_several_photos_are_one_undo_step() {
        let mut photos = three_photos();
        photos.write(vec![(FIRST, in_city("Bonn"))]);

        photos.save_marks(vec![(FIRST, rated(3)), (SECOND, rated(3))]);
        photos.undo_latest();

        let ratings = [FIRST, SECOND].map(|photo| photos.marks(photo).unwrap().rating);
        assert_eq!(ratings, [Rating::default(), Rating::default()]);
        assert_eq!(city_of(&photos, FIRST), Some("Bonn"));
        photos.redo_latest();
        assert_eq!(
            photos.marks(SECOND).unwrap().rating,
            Rating::new(3).unwrap()
        );
    }

    #[test]
    fn undoing_older_marks_leaves_marks_set_since_alone() {
        let mut photos = three_photos();
        let rated_first = photos.save_marks(vec![(FIRST, rated(3))]).unwrap();
        photos.save_marks(vec![(FIRST, MarkEdit::Tagged(true))]);

        photos.undo_step(rated_first);

        let marks = photos.marks(FIRST).unwrap();
        assert_eq!((marks.rating, marks.tagged), (Rating::default(), true));
    }

    #[test]
    fn marks_already_set_are_no_undo_step() {
        let mut photos = three_photos();

        let step = photos.save_marks(vec![(FIRST, rated(0))]);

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
        photos.record_outside(OutsideStep::CaptureTimeShift);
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
        assert_eq!(ratings, [Rating::default(), Rating::default()]);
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

        fn save(&mut self, _: &Path, _: MetadataChange) {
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
        photos.save_marks(vec![(FIRST, MarkEdit::Tagged(true))]);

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

        fn save(&mut self, _: &Path, _: MetadataChange) {}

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

        fn save(&mut self, _: &Path, _: MetadataChange) {}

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
    fn a_photo_counts_as_captionless_only_once_its_metadata_is_read() {
        let mut photos = EditedPhotos::new(MemoryStore::default());
        photos.expect_a_scan_of([FIRST]);
        assert!(!photos.is_captionless(FIRST));

        photos.note_scanned(&[FIRST]);

        assert!(photos.is_captionless(FIRST));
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
        photos.adopt_date_created(FIRST, Some("2026-12-01".into()), None);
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
        photos.save_marks(vec![(FIRST, MarkEdit::Tagged(true))]);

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
