use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use photorig_core::path::display_path;
use photorig_core::{ImageRecord, another_clip_has_the_name, clip_picture_beside, is_video_path};
use photorig_ingest::rename_without_replacing;
use rune::TrashError;

use crate::durable_copy::{self, DurableCopyError};

const VOICE_MEMO_EXTENSION: &str = "wav";

type MoveFile = fn(&Path, &Path) -> Result<(), FileOpError>;

#[derive(Debug, thiserror::Error)]
pub(crate) enum FileOpError {
    #[error("cannot move {from} to {to}")]
    Move {
        from: PathBuf,
        to: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot copy {from} to {to}")]
    Copy {
        from: PathBuf,
        to: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot list {path}")]
    ListFolder {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot delete {}", display_path(path))]
    Delete { path: PathBuf, source: TrashError },
    #[error("{} appeared while it was being copied", .path.display())]
    NameTakenMeanwhile { path: PathBuf },
    #[error("could not put back {}", describe_stranded(stranded))]
    PartlyMoved {
        #[source]
        cause: Box<FileOpError>,
        stranded: Vec<MovedFile>,
    },
    #[error("{0}")]
    MetadataNotSaved(String),
    #[error("the work stopped unexpectedly")]
    StoppedUnexpectedly,
    #[error("{path}: {reason}")]
    RejectedName { path: PathBuf, reason: &'static str },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MovedFile {
    pub(crate) from: PathBuf,
    pub(crate) to: PathBuf,
}

impl FileOpError {
    fn stranded(&self) -> &[MovedFile] {
        match self {
            Self::PartlyMoved { stranded, .. } => stranded,
            _ => &[],
        }
    }
}

fn describe_stranded(stranded: &[MovedFile]) -> String {
    let now_and_before: Vec<String> = (stranded.iter())
        .map(|file| {
            let now = display_path(&file.to);
            let before = display_path(&file.from);
            format!("{now} (was {before})")
        })
        .collect();
    now_and_before.join(", ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhotoFiles {
    pub(crate) photo: PathBuf,
    pub(crate) files: Vec<PathBuf>,
}

pub(crate) fn photo_files_of(record: &ImageRecord) -> PhotoFiles {
    PhotoFiles {
        photo: record.path.clone(),
        files: file_set_of(record),
    }
}

pub(crate) fn any_file_trashed(outcome: &Result<(), TrashError>) -> bool {
    match outcome {
        Ok(()) => true,
        Err(TrashError::Batch { succeeded, .. }) => !succeeded.is_empty(),
        Err(_) => false,
    }
}

pub(crate) fn trashed_files<'files>(
    photos: &'files [PhotoFiles],
    outcome: &'files Result<(), TrashError>,
) -> HashSet<&'files Path> {
    match outcome {
        Ok(()) => (photos.iter())
            .flat_map(|photo| &photo.files)
            .map(PathBuf::as_path)
            .collect(),
        Err(TrashError::Batch { succeeded, .. }) => {
            succeeded.iter().map(PathBuf::as_path).collect()
        }
        Err(_) => HashSet::new(),
    }
}

pub(crate) fn failed_deletions(
    photos: &[PhotoFiles],
    outcome: &Result<(), TrashError>,
) -> Vec<FileOpError> {
    match outcome {
        Ok(()) => Vec::new(),
        Err(TrashError::Batch { succeeded, failed }) => photos
            .iter()
            .filter_map(|photo| {
                let failed_here: Vec<_> = failed
                    .iter()
                    .filter(|failure| photo.files.contains(&failure.path))
                    .cloned()
                    .collect();
                let succeeded_here = succeeded
                    .iter()
                    .filter(|path| photo.files.contains(path))
                    .cloned()
                    .collect();
                (!failed_here.is_empty()).then(|| FileOpError::Delete {
                    path: photo.photo.clone(),
                    source: TrashError::Batch {
                        succeeded: succeeded_here,
                        failed: failed_here,
                    },
                })
            })
            .collect(),
        Err(whole_request_failure) => photos
            .iter()
            .map(|photo| FileOpError::Delete {
                path: photo.photo.clone(),
                source: whole_request_failure.clone(),
            })
            .collect(),
    }
}

pub(crate) fn file_set_of(record: &ImageRecord) -> Vec<PathBuf> {
    let mut paths = vec![record.path.clone()];
    paths.extend(record.companion.clone());
    paths.extend(record.voice_memo.clone());
    paths.extend(clip_picture_of(&record.path));
    let mut sidecars = Vec::new();
    // Not the voice memo: beside a video, the `a.xmp` that `a.wav` points at is another file's.
    for photo in std::iter::once(&record.path).chain(&record.companion) {
        match photorig_meta::existing_sidecar_of(photo) {
            Some(sidecar) if !sidecars.contains(&sidecar) => sidecars.push(sidecar),
            _ => {}
        }
    }
    paths.extend(sidecars);
    paths
}

// A clip of another format under the same name may be the picture's owner, so then it stays.
fn clip_picture_of(path: &Path) -> Option<PathBuf> {
    if !is_video_path(path) {
        return None;
    }
    clip_picture_beside(path).filter(|_| !another_clip_has_the_name(path))
}

pub(crate) fn base_name_of(path: &Path) -> String {
    split_base_name(path).0
}

pub(crate) fn with_base(path: &Path, base: &str) -> PathBuf {
    let extensions = split_base_name(path).1;
    match extensions.is_empty() {
        true => path.with_file_name(base),
        false => path.with_file_name(format!("{base}.{extensions}")),
    }
}

// An own sidecar such as `name.mov.xmp` is named `name` with the extensions `mov.xmp`.
fn split_base_name(path: &Path) -> (String, String) {
    let text_of = |part: Option<&std::ffi::OsStr>| {
        part.map(|part| part.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let base = text_of(path.file_stem());
    let extension = text_of(path.extension());
    let described = Path::new(&base);
    match photorig_meta::is_xmp_path(path) && photorig_meta::may_yield_the_shared_sidecar(described)
    {
        true => (
            text_of(described.file_stem()),
            format!("{}.{extension}", text_of(described.extension())),
        ),
        false => (base, extension),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlacedPhoto {
    pub(crate) photo: PathBuf,
    pub(crate) files: Vec<MovedFile>,
}

#[derive(Debug, Default)]
pub(crate) struct BatchOutcome {
    pub(crate) placed: Vec<PlacedPhoto>,
    pub(crate) failures: Vec<FileOpError>,
    pub(crate) cancelled: bool,
}

impl BatchOutcome {
    fn failed_before_starting(failure: FileOpError) -> Self {
        Self {
            failures: vec![failure],
            ..Self::default()
        }
    }

    pub(crate) fn moves(&self) -> Vec<MovedFile> {
        (self.placed.iter())
            .flat_map(|placed| placed.files.iter().cloned())
            .collect()
    }

    pub(crate) fn stopped_unexpectedly(&self) -> bool {
        (self.failures.iter()).any(|failure| matches!(failure, FileOpError::StoppedUnexpectedly))
    }

    // Always from where a file was when the operation started to where it is now.
    pub(crate) fn stranded(&self) -> Vec<MovedFile> {
        (self.failures.iter())
            .flat_map(|failure| failure.stranded().iter().cloned())
            .collect()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RenamePlan {
    pub(crate) record: ImageRecord,
    pub(crate) new_base: String,
}

pub(crate) fn copy_photos(
    records: &[ImageRecord],
    destination: &Path,
    refuse_unsaved: impl Fn(&Path) -> Result<(), String>,
    before_each_photo: impl FnMut(usize, &Path) -> ControlFlow<()>,
) -> BatchOutcome {
    let mut taken = match TakenStems::in_folder(destination) {
        Ok(taken) => taken,
        Err(failure) => return BatchOutcome::failed_before_starting(failure),
    };
    place_each_photo(records, path_of_record, before_each_photo, |record| {
        refuse_unsaved(&record.path).map_err(FileOpError::MetadataNotSaved)?;
        copy_one_photo(record, destination, &mut taken)
    })
}

pub(crate) fn move_photos(
    records: &[ImageRecord],
    destination: &Path,
    before_each_photo: impl FnMut(usize, &Path) -> ControlFlow<()>,
) -> BatchOutcome {
    let mut taken = match TakenStems::in_folder(destination) {
        Ok(taken) => taken,
        Err(failure) => return BatchOutcome::failed_before_starting(failure),
    };
    place_each_photo(records, path_of_record, before_each_photo, |record| {
        move_one_photo(record, destination, &mut taken, move_file)
    })
}

pub(crate) fn rename_photos(
    plans: &[RenamePlan],
    before_each_photo: impl FnMut(usize, &Path) -> ControlFlow<()>,
) -> BatchOutcome {
    let mut taken_by_folder = HashMap::new();
    let shared_names = files_of_photos_sharing_a_name(plans);
    place_each_photo(plans, path_of_plan, before_each_photo, |plan| {
        let group = NameGroup::of(&plan.record.path, &plan.new_base);
        let leaving = shared_names.get(&group).map_or(&[][..], Vec::as_slice);
        rename_one_photo(plan, leaving, &mut taken_by_folder)
    })
}

// A video and the photo beside it are two records, and are given one name all the same.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct NameGroup {
    folder: PathBuf,
    lowercase_stem: String,
    wanted_base: String,
}

impl NameGroup {
    fn of(photo: &Path, wanted_base: &str) -> Self {
        Self {
            folder: folder_of(photo),
            lowercase_stem: lowercase_stem_of(photo),
            wanted_base: wanted_base.to_owned(),
        }
    }
}

fn files_of_photos_sharing_a_name(plans: &[RenamePlan]) -> HashMap<NameGroup, Vec<PathBuf>> {
    let mut plans_by_group: HashMap<NameGroup, Vec<&RenamePlan>> = HashMap::new();
    for plan in plans {
        let group = NameGroup::of(&plan.record.path, &plan.new_base);
        plans_by_group.entry(group).or_default().push(plan);
    }
    (plans_by_group.into_iter())
        .filter(|(_, plans)| plans.len() > 1)
        .map(|(group, plans)| {
            let files = plans.iter().flat_map(|plan| file_set_of(&plan.record));
            (group, files.collect())
        })
        .collect()
}

fn path_of_record(record: &ImageRecord) -> &Path {
    &record.path
}

fn path_of_plan(plan: &RenamePlan) -> &Path {
    &plan.record.path
}

fn place_each_photo<Item>(
    items: &[Item],
    photo_of: fn(&Item) -> &Path,
    mut before_each_photo: impl FnMut(usize, &Path) -> ControlFlow<()>,
    mut place_photo: impl FnMut(&Item) -> Result<PlacedPhoto, FileOpError>,
) -> BatchOutcome {
    let mut outcome = BatchOutcome::default();
    // The outcome stays outside, so the photos placed before a panic are still reported.
    let placing = catch_unwind(AssertUnwindSafe(|| {
        for (position, item) in items.iter().enumerate() {
            if before_each_photo(position, photo_of(item)).is_break() {
                outcome.cancelled = true;
                break;
            }
            match place_photo(item) {
                Ok(placed) => outcome.placed.push(placed),
                Err(failure) => outcome.failures.push(failure),
            }
        }
    }));
    if placing.is_err() {
        outcome.failures.push(FileOpError::StoppedUnexpectedly);
    }
    outcome
}

fn rename_one_photo(
    plan: &RenamePlan,
    leaving_with_it: &[PathBuf],
    taken_by_folder: &mut HashMap<PathBuf, TakenStems>,
) -> Result<PlacedPhoto, FileOpError> {
    reject_unsafe_base(&plan.record, &plan.new_base)?;
    let files = file_set_of(&plan.record);
    let folder = folder_of(&plan.record.path);
    let taken = taken_stems_in(taken_by_folder, &folder)?;
    let released: Vec<&PathBuf> = files.iter().filter(|file| taken.release(file)).collect();
    let group = NameGroup::of(&plan.record.path, &plan.new_base);
    let base = taken.base_for(&group, &files, leaving_with_it);
    match move_files_to_base(&files, &folder, &base, move_file) {
        Ok(moves) => {
            taken.take_all(moves.iter().map(|moved| &moved.to));
            taken.remember_name(group, base, &moves);
            Ok(placed(&plan.record, moves))
        }
        Err(failure) => {
            taken.take_all(released);
            taken.take_all(failure.stranded().iter().map(|file| &file.to));
            Err(failure)
        }
    }
}

fn move_one_photo(
    record: &ImageRecord,
    destination: &Path,
    taken: &mut TakenStems,
    move_one: MoveFile,
) -> Result<PlacedPhoto, FileOpError> {
    let files = file_set_of(record);
    let group = NameGroup::of(&record.path, &base_name_of(&record.path));
    let base = taken.base_for(&group, &files, &[]);
    let moves = move_files_to_base(&files, destination, &base, move_one)
        .inspect_err(|failure| taken.take_all(failure.stranded().iter().map(|file| &file.to)))?;
    taken.take_all(moves.iter().map(|moved| &moved.to));
    taken.remember_name(group, base, &moves);
    Ok(placed(record, moves))
}

fn copy_one_photo(
    record: &ImageRecord,
    destination: &Path,
    taken: &mut TakenStems,
) -> Result<PlacedPhoto, FileOpError> {
    let files = file_set_of(record);
    let group = NameGroup::of(&record.path, &base_name_of(&record.path));
    let base = taken.base_for(&group, &files, &[]);
    let copies = copy_files_to_base(&files, destination, &base)?;
    taken.take_all(copies.iter().map(|copied| &copied.to));
    taken.remember_name(group, base, &copies);
    Ok(placed(record, copies))
}

fn placed(record: &ImageRecord, files: Vec<MovedFile>) -> PlacedPhoto {
    PlacedPhoto {
        photo: record.path.clone(),
        files,
    }
}

fn taken_stems_in<'taken>(
    taken_by_folder: &'taken mut HashMap<PathBuf, TakenStems>,
    folder: &Path,
) -> Result<&'taken mut TakenStems, FileOpError> {
    match taken_by_folder.entry(folder.to_owned()) {
        Entry::Occupied(entry) => Ok(entry.into_mut()),
        Entry::Vacant(entry) => Ok(entry.insert(TakenStems::in_folder(folder)?)),
    }
}

fn copy_files_to_base(
    files: &[PathBuf],
    destination: &Path,
    base: &str,
) -> Result<Vec<MovedFile>, FileOpError> {
    let mut copies: Vec<MovedFile> = Vec::new();
    for from in files {
        let target = destination.join(file_name_of(&with_base(from, base)));
        if let Err(failure) = durable_copy::copy_durably(from, &target) {
            remove_copies(&copies);
            return Err(copy_error(from, &target, failure));
        }
        copies.push(MovedFile {
            from: from.clone(),
            to: target,
        });
    }
    Ok(copies)
}

fn remove_copies(copies: &[MovedFile]) {
    for copy in copies {
        durable_copy::remove_copy(&copy.to);
    }
}

pub(crate) fn undo_photos(
    photos: &[PlacedPhoto],
    before_each_photo: impl FnMut(usize, &Path) -> ControlFlow<()>,
) -> BatchOutcome {
    let latest_first: Vec<PlacedPhoto> = photos.iter().rev().cloned().collect();
    place_each_photo(
        &latest_first,
        |placed| &placed.photo,
        before_each_photo,
        undo_one_photo,
    )
}

fn undo_one_photo(placed: &PlacedPhoto) -> Result<PlacedPhoto, FileOpError> {
    let files = files_to_put_back(placed);
    let mut put_back = Vec::new();
    for one in files.iter().rev() {
        if let Err(failure) = move_file(&one.to, &one.from) {
            return Err(after_rolling_back(failure, &put_back, move_file));
        }
        put_back.push(MovedFile {
            from: one.to.clone(),
            to: one.from.clone(),
        });
    }
    Ok(PlacedPhoto {
        photo: placed.photo.clone(),
        files,
    })
}

fn files_to_put_back(placed: &PlacedPhoto) -> Vec<MovedFile> {
    let mut moves = placed.files.clone();
    let photos = (placed.files.iter())
        .filter(|moved| photorig_meta::extension_of(&moved.from) != VOICE_MEMO_EXTENSION);
    for moved in photos {
        let Some(sidecar) = photorig_meta::existing_sidecar_of(&moved.to) else {
            continue;
        };
        if !moves.iter().any(|one| one.to == sidecar) {
            moves.push(MovedFile {
                from: where_a_sidecar_goes_back(&sidecar, &moved.from),
                to: sidecar,
            });
        }
    }
    moves
}

fn where_a_sidecar_goes_back(sidecar: &Path, photo_before: &Path) -> PathBuf {
    let is_shared_name = split_base_name(sidecar).1.eq_ignore_ascii_case("xmp");
    match is_shared_name && photorig_meta::may_yield_the_shared_sidecar(photo_before) {
        // A picture of the same name may have stayed behind, and `name.xmp` is its own.
        true => photorig_meta::sidecar_path_to_give_back(photo_before),
        false => {
            let renamed = with_base(sidecar, &base_name_of(photo_before));
            photo_before.with_file_name(file_name_of(&renamed))
        }
    }
}

fn move_files_to_base(
    files: &[PathBuf],
    destination: &Path,
    base: &str,
    move_one: MoveFile,
) -> Result<Vec<MovedFile>, FileOpError> {
    let mut moves = Vec::new();
    for from in files {
        let target = destination.join(file_name_of(&with_base(from, base)));
        if let Err(failure) = move_one(from, &target) {
            return Err(after_rolling_back(failure, &moves, move_one));
        }
        moves.push(MovedFile {
            from: from.clone(),
            to: target,
        });
    }
    Ok(moves)
}

fn after_rolling_back(cause: FileOpError, moved: &[MovedFile], move_one: MoveFile) -> FileOpError {
    let stranded: Vec<MovedFile> = (moved.iter().rev())
        .filter(|one| move_one(&one.to, &one.from).is_err())
        .cloned()
        .collect();
    match stranded.is_empty() {
        true => cause,
        false => FileOpError::PartlyMoved {
            cause: Box::new(cause),
            stranded,
        },
    }
}

#[derive(Debug, Default)]
struct TakenStems {
    files_per_lowercase_stem: HashMap<String, usize>,
    given_names: HashMap<NameGroup, GivenName>,
}

#[derive(Debug)]
struct GivenName {
    base: String,
    lowercase_extensions: HashSet<String>,
}

impl GivenName {
    // Two files of one extension under one name would be one file.
    fn has_room_for(&self, files: &[PathBuf]) -> bool {
        (files.iter()).all(|file| {
            !self
                .lowercase_extensions
                .contains(&lowercase_extensions_of(file))
        })
    }
}

impl TakenStems {
    fn in_folder(folder: &Path) -> Result<Self, FileOpError> {
        let list_error = |source| FileOpError::ListFolder {
            path: folder.to_owned(),
            source,
        };
        let mut taken = Self::default();
        for entry in std::fs::read_dir(folder).map_err(list_error)?.flatten() {
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if !is_folder {
                taken.take(&entry.path());
            }
        }
        Ok(taken)
    }

    fn base_for(
        &mut self,
        group: &NameGroup,
        files: &[PathBuf],
        leaving_too: &[PathBuf],
    ) -> String {
        if let Some(given) = self.given_names.get(group)
            && given.has_room_for(files)
        {
            return given.base.clone();
        }
        let released: Vec<&PathBuf> = (leaving_too.iter())
            .filter(|file| !files.contains(file) && self.release(file))
            .collect();
        let base = self.first_free_base(&group.wanted_base);
        self.take_all(released);
        base
    }

    fn remember_name(&mut self, group: NameGroup, base: String, placed: &[MovedFile]) {
        let given = self.given_names.entry(group).or_insert_with(|| GivenName {
            base,
            lowercase_extensions: HashSet::new(),
        });
        let extensions = placed
            .iter()
            .map(|moved| lowercase_extensions_of(&moved.to));
        given.lowercase_extensions.extend(extensions);
    }

    fn first_free_base(&self, wanted_base: &str) -> String {
        let is_free = |base: &String| {
            !self
                .files_per_lowercase_stem
                .contains_key(&base.to_lowercase())
        };
        let suffixed = (1u32..).map(|number| format!("{wanted_base}_{number}"));
        let mut candidates = std::iter::once(wanted_base.to_owned()).chain(suffixed);
        candidates
            .find(is_free)
            .expect("the candidate bases never run out")
    }

    fn take_all<'file>(&mut self, files: impl IntoIterator<Item = &'file PathBuf>) {
        for file in files {
            self.take(file);
        }
    }

    fn take(&mut self, file: &Path) {
        *self
            .files_per_lowercase_stem
            .entry(lowercase_stem_of(file))
            .or_default() += 1;
    }

    fn release(&mut self, file: &Path) -> bool {
        let stem = lowercase_stem_of(file);
        let Entry::Occupied(mut entry) = self.files_per_lowercase_stem.entry(stem) else {
            return false;
        };
        match *entry.get() {
            1 => {
                entry.remove();
            }
            _ => *entry.get_mut() -= 1,
        }
        true
    }
}

fn lowercase_stem_of(file: &Path) -> String {
    base_name_of(file).to_lowercase()
}

fn lowercase_extensions_of(file: &Path) -> String {
    split_base_name(file).1.to_lowercase()
}

fn folder_of(path: &Path) -> PathBuf {
    path.parent().unwrap_or(Path::new(".")).to_owned()
}

fn reject_unsafe_base(record: &ImageRecord, base: &str) -> Result<(), FileOpError> {
    match is_safe_base(base) {
        true => Ok(()),
        false => Err(FileOpError::RejectedName {
            path: record.path.clone(),
            reason: "the new name is empty or holds a path separator",
        }),
    }
}

fn move_file(from: &Path, to: &Path) -> Result<(), FileOpError> {
    if from == to {
        return Ok(());
    }
    match rename_without_replacing(from, to) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == ErrorKind::CrossesDevices => {
            move_file_across_drives(from, to)
        }
        // A case-insensitive drive finds the file itself under the new spelling.
        Err(source)
            if source.kind() == ErrorKind::AlreadyExists && respells_the_same_file(from, to) =>
        {
            std::fs::rename(from, to).map_err(|source| move_failure(from, to, source))
        }
        Err(source) => Err(move_failure(from, to, source)),
    }
}

fn respells_the_same_file(from: &Path, to: &Path) -> bool {
    let lowercase_name = |path: &Path| file_name_of(path).to_string_lossy().to_lowercase();
    let differ_only_in_case =
        from.parent() == to.parent() && lowercase_name(from) == lowercase_name(to);
    let is_known_not_to_be_listed_as_asked = || {
        std::fs::read_dir(folder_of(to)).is_ok_and(|mut entries| {
            entries.all(|entry| entry.is_ok_and(|entry| entry.path() != to))
        })
    };
    differ_only_in_case && is_known_not_to_be_listed_as_asked()
}

fn move_failure(from: &Path, to: &Path, source: std::io::Error) -> FileOpError {
    FileOpError::Move {
        from: from.to_owned(),
        to: to.to_owned(),
        source,
    }
}

fn move_file_across_drives(from: &Path, to: &Path) -> Result<(), FileOpError> {
    durable_copy::move_durably(from, to).map_err(|failure| move_error(from, to, failure))
}

fn move_error(from: &Path, to: &Path, failure: DurableCopyError) -> FileOpError {
    match failure {
        DurableCopyError::NameTakenMeanwhile(path) => FileOpError::NameTakenMeanwhile { path },
        DurableCopyError::Failed(source) => move_failure(from, to, source),
    }
}

fn copy_error(from: &Path, to: &Path, failure: DurableCopyError) -> FileOpError {
    match failure {
        DurableCopyError::NameTakenMeanwhile(path) => FileOpError::NameTakenMeanwhile { path },
        DurableCopyError::Failed(source) => FileOpError::Copy {
            from: from.to_owned(),
            to: to.to_owned(),
            source,
        },
    }
}

fn file_name_of(path: &Path) -> PathBuf {
    PathBuf::from(path.file_name().unwrap_or(path.as_os_str()))
}

fn is_safe_base(base: &str) -> bool {
    !base.trim().is_empty() && !base.contains(['/', '\\']) && base != "." && base != ".."
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::record_named;

    fn rename_photo(record: &ImageRecord, new_base: &str) -> Result<Vec<MovedFile>, FileOpError> {
        let plan = RenamePlan {
            record: record.clone(),
            new_base: new_base.to_owned(),
        };
        let mut taken_by_folder = HashMap::new();
        rename_one_photo(&plan, &[], &mut taken_by_folder).map(|placed| placed.files)
    }

    fn rename_back(moves: &[MovedFile]) -> Result<(), FileOpError> {
        for one in moves.iter().rev() {
            move_file(&one.to, &one.from)?;
        }
        Ok(())
    }

    fn move_photo(record: &ImageRecord, destination: &Path) -> Result<Vec<MovedFile>, FileOpError> {
        move_photo_using(record, destination, move_file)
    }

    fn move_photo_using(
        record: &ImageRecord,
        destination: &Path,
        move_one: MoveFile,
    ) -> Result<Vec<MovedFile>, FileOpError> {
        let mut taken = TakenStems::in_folder(destination)?;
        move_one_photo(record, destination, &mut taken, move_one).map(|placed| placed.files)
    }

    fn copy_photo(record: &ImageRecord, destination: &Path) -> Result<Vec<MovedFile>, FileOpError> {
        let mut taken = TakenStems::in_folder(destination)?;
        copy_one_photo(record, destination, &mut taken).map(|placed| placed.files)
    }

    fn photo_in(folder: &Path, name: &str) -> ImageRecord {
        let mut record = record_named(name);
        record.path = folder.join(name);
        record
    }

    fn photo_with_companions(folder: &Path, base: &str) -> ImageRecord {
        let mut record = photo_in(folder, &format!("{base}.NEF"));
        for extension in ["jpg", "WAV"] {
            let path = folder.join(format!("{base}.{extension}"));
            std::fs::write(&path, b"companion").unwrap();
        }
        std::fs::write(folder.join(format!("{base}.xmp")), b"<x/>").unwrap();
        record.companion = Some(folder.join(format!("{base}.jpg")));
        record.voice_memo = Some(folder.join(format!("{base}.WAV")));
        record
    }

    fn existing(folder: &Path, name: &str) -> bool {
        folder.join(name).exists()
    }

    #[test]
    fn a_move_never_replaces_a_file_that_appeared_after_the_folder_was_listed() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"mine").unwrap();
        let destination = tempfile::tempdir().unwrap();
        let mut taken = TakenStems::in_folder(destination.path()).unwrap();
        std::fs::write(destination.path().join("a.NEF"), b"theirs").unwrap();
        let record = photo_in(folder.path(), "a.NEF");

        let moved = move_one_photo(&record, destination.path(), &mut taken, move_file);

        assert!(matches!(moved, Err(FileOpError::Move { .. })));
        assert_eq!(
            std::fs::read(destination.path().join("a.NEF")).unwrap(),
            b"theirs"
        );
        assert!(existing(folder.path(), "a.NEF"));
    }

    // Takes the raw's old name as it leaves and the next file's new name, so neither way works.
    fn move_and_block_the_way_back(from: &Path, to: &Path) -> Result<(), FileOpError> {
        move_file(from, to)?;
        if from.extension().is_some_and(|extension| extension == "NEF") {
            std::fs::write(from, b"theirs").unwrap();
            std::fs::write(to.with_extension("jpg"), b"theirs").unwrap();
        }
        Ok(())
    }

    #[test]
    fn a_move_that_cannot_be_rolled_back_says_where_the_file_is_now() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();

        let failure =
            move_photo_using(&record, destination.path(), move_and_block_the_way_back).unwrap_err();

        let stranded = MovedFile {
            from: folder.path().join("a.NEF"),
            to: destination.path().join("a.NEF"),
        };
        assert_eq!(failure.stranded(), [stranded]);
        assert!(
            failure
                .to_string()
                .contains(&display_path(destination.path()))
        );
    }

    #[test]
    fn an_undo_never_replaces_a_file_that_took_the_old_name() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"mine").unwrap();
        let record = photo_in(folder.path(), "a.NEF");
        let renamed = placed(&record, rename_photo(&record, "final").unwrap());
        std::fs::write(folder.path().join("a.NEF"), b"theirs").unwrap();

        let undone = undo_one_photo(&renamed);

        assert!(undone.is_err());
        assert_eq!(
            std::fs::read(folder.path().join("a.NEF")).unwrap(),
            b"theirs"
        );
        assert!(existing(folder.path(), "final.NEF"));
    }

    #[test]
    fn only_another_spelling_of_a_file_that_is_not_listed_under_it_is_a_case_change() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let from = folder.path().join("a.NEF");
        let other_case = folder.path().join("A.NEF");

        assert!(respells_the_same_file(&from, &other_case));
        assert!(!respells_the_same_file(&from, &folder.path().join("b.NEF")));
        std::fs::write(&other_case, b"another file").unwrap();
        let both_listed = std::fs::read_dir(folder.path()).unwrap().count() == 2;
        assert_eq!(!respells_the_same_file(&from, &other_case), both_listed);
        let unlisted = folder.path().join("gone");
        assert!(!respells_the_same_file(
            &unlisted.join("a.NEF"),
            &unlisted.join("A.NEF")
        ));
    }

    #[test]
    fn a_batch_that_panics_still_reports_the_photos_placed_before() {
        let (_folder, records) = folder_of_photos(&["a.NEF", "b.NEF"]);
        let destination = tempfile::tempdir().unwrap();

        let outcome = move_photos(&records, destination.path(), |position, _| {
            assert_eq!(position, 0, "the second photo is made to panic");
            ControlFlow::Continue(())
        });

        assert_eq!(outcome.placed.len(), 1);
        assert!(outcome.stopped_unexpectedly());
    }

    #[test]
    fn a_rename_carries_the_pair_the_memo_and_the_sidecar() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");

        let moves = rename_photo(&record, "final").unwrap();

        assert_eq!(moves.len(), 4);
        assert!(existing(folder.path(), "final.NEF"));
        assert!(existing(folder.path(), "final.jpg"));
        assert!(existing(folder.path(), "final.WAV"));
        assert!(existing(folder.path(), "final.xmp"));
        assert!(!existing(folder.path(), "a.NEF"));
        assert!(!existing(folder.path(), "a.jpg"));
        assert!(!existing(folder.path(), "a.WAV"));
        assert!(!existing(folder.path(), "a.xmp"));
    }

    #[test]
    fn a_dot_in_a_new_name_stays_part_of_every_files_name() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");

        rename_photo(&record, "J. Doe").unwrap();

        assert_eq!(
            sorted_names(folder.path()),
            ["J. Doe.NEF", "J. Doe.WAV", "J. Doe.jpg", "J. Doe.xmp"]
        );
    }

    #[test]
    fn a_rename_carries_an_uppercase_sidecar_and_keeps_its_case() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("ND5_0836.NEF"), b"raw").unwrap();
        std::fs::write(folder.path().join("ND5_0836.XMP"), b"<x:xmpmeta/>").unwrap();
        let record = photo_in(folder.path(), "ND5_0836.NEF");

        rename_photo(&record, "final").unwrap();

        let mut names: Vec<String> = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["final.NEF", "final.XMP"]);
    }

    #[test]
    fn a_clash_gets_a_numeric_suffix_and_never_overwrites() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"first").unwrap();
        std::fs::write(folder.path().join("b.NEF"), b"second").unwrap();
        let record = photo_in(folder.path(), "a.NEF");

        rename_photo(&record, "b").unwrap();

        assert_eq!(
            std::fs::read(folder.path().join("b.NEF")).unwrap(),
            b"second"
        );
        assert_eq!(
            std::fs::read(folder.path().join("b_1.NEF")).unwrap(),
            b"first"
        );
    }

    #[test]
    fn undoing_a_rename_puts_every_companion_back() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");

        let moves = rename_photo(&record, "final").unwrap();
        rename_back(&moves).unwrap();

        assert!(existing(folder.path(), "a.NEF"));
        assert!(existing(folder.path(), "a.jpg"));
        assert!(existing(folder.path(), "a.WAV"));
        assert!(existing(folder.path(), "a.xmp"));
        assert!(!existing(folder.path(), "final.NEF"));
    }

    #[test]
    fn a_move_lands_every_companion_in_the_destination() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();

        let moves = move_photo(&record, destination.path()).unwrap();

        assert_eq!(moves.len(), 4);
        assert!(existing(destination.path(), "a.NEF"));
        assert!(existing(destination.path(), "a.jpg"));
        assert!(existing(destination.path(), "a.WAV"));
        assert!(existing(destination.path(), "a.xmp"));
        assert!(!existing(folder.path(), "a.NEF"));
    }

    #[test]
    fn moving_onto_an_existing_name_suffices_instead_of_overwriting() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"one").unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(destination.path().join("a.NEF"), b"already there").unwrap();
        let record = photo_in(folder.path(), "a.NEF");

        move_photo(&record, destination.path()).unwrap();

        assert_eq!(
            std::fs::read(destination.path().join("a.NEF")).unwrap(),
            b"already there"
        );
        assert_eq!(
            std::fs::read(destination.path().join("a_1.NEF")).unwrap(),
            b"one"
        );
    }

    #[test]
    fn a_copy_leaves_the_originals_alone() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();

        let copies = copy_photo(&record, destination.path()).unwrap();

        assert_eq!(copies.len(), 4);
        assert!(existing(folder.path(), "a.NEF"));
        assert!(existing(destination.path(), "a.NEF"));
        assert!(existing(destination.path(), "a.jpg"));
        assert!(existing(destination.path(), "a.WAV"));
        assert!(existing(destination.path(), "a.xmp"));
    }

    #[test]
    fn the_files_of_a_photo_are_its_pair_voice_memo_and_sidecar() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");

        let photo = photo_files_of(&record);

        assert_eq!(photo.photo, record.path);
        assert_eq!(
            photo.files,
            ["a.NEF", "a.jpg", "a.WAV", "a.xmp"].map(|name| folder.path().join(name))
        );
    }

    #[test]
    fn a_clips_picture_follows_it_unless_a_clip_of_another_format_shares_the_name() {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "a.MP4", "a.THM", "b.MP4", "b.MOV", "b.THM", "c.MP4", "c.thm",
        ] {
            std::fs::write(folder.path().join(name), b"x").unwrap();
        }

        for name in ["a.MP4", "b.MP4", "c.MP4"] {
            rename_photo(
                &photo_in(folder.path(), name),
                &format!("new_{}", &name[..1]),
            )
            .unwrap();
        }

        // Lowercased: a file system may ignore the case, but each file must be there once.
        let mut names: Vec<String> = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_lowercase())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "b.mov",
                "b.thm",
                "new_a.mp4",
                "new_a.thm",
                "new_b.mp4",
                "new_c.mp4",
                "new_c.thm"
            ]
        );
    }

    fn photo_files(base: &str) -> PhotoFiles {
        PhotoFiles {
            photo: format!("/shoot/{base}.NEF").into(),
            files: ["NEF", "jpg", "xmp"]
                .map(|extension| format!("/shoot/{base}.{extension}").into())
                .to_vec(),
        }
    }

    fn failure_of(path: &str) -> rune::TrashFailure {
        rune::TrashFailure {
            path: path.into(),
            reason: "locked".into(),
        }
    }

    #[test]
    fn a_trash_that_succeeds_fails_no_photo() {
        let photos = [photo_files("a"), photo_files("b")];

        assert!(failed_deletions(&photos, &Ok(())).is_empty());
    }

    #[test]
    fn a_failed_companion_fails_only_the_photo_it_belongs_to() {
        let photos = [photo_files("a"), photo_files("b")];
        let outcome = Err(TrashError::Batch {
            succeeded: vec!["/shoot/a.NEF".into(), "/shoot/b.NEF".into()],
            failed: vec![failure_of("/shoot/a.xmp")],
        });

        let failures = failed_deletions(&photos, &outcome);

        assert_eq!(failures.len(), 1);
        let FileOpError::Delete { path, source } = &failures[0] else {
            panic!("expected a delete failure");
        };
        assert_eq!(path, &PathBuf::from("/shoot/a.NEF"));
        assert_eq!(
            source,
            &TrashError::Batch {
                succeeded: vec!["/shoot/a.NEF".into()],
                failed: vec![failure_of("/shoot/a.xmp")],
            }
        );
    }

    #[test]
    fn files_are_trashed_when_the_request_succeeded_or_a_batch_moved_some() {
        let moved_some = Err(TrashError::Batch {
            succeeded: vec!["/shoot/a.NEF".into()],
            failed: vec![failure_of("/shoot/a.xmp")],
        });
        let moved_none = Err(TrashError::Batch {
            succeeded: Vec::new(),
            failed: vec![failure_of("/shoot/a.xmp")],
        });

        assert!(any_file_trashed(&Ok(())));
        assert!(any_file_trashed(&moved_some));
        assert!(!any_file_trashed(&moved_none));
        assert!(!any_file_trashed(&Err(TrashError::Failed(
            "no trash".into()
        ))));
    }

    #[test]
    fn a_trash_that_succeeds_trashes_every_file_of_every_photo() {
        let photos = [photo_files("a"), photo_files("b")];

        let trashed = trashed_files(&photos, &Ok(()));

        assert_eq!(trashed.len(), 6);
        assert!(trashed.contains(Path::new("/shoot/b.xmp")));
    }

    #[test]
    fn a_batch_trashes_only_the_files_it_succeeded_with() {
        let photos = [photo_files("a")];
        let outcome = Err(TrashError::Batch {
            succeeded: vec!["/shoot/a.NEF".into()],
            failed: vec![failure_of("/shoot/a.xmp")],
        });

        let trashed = trashed_files(&photos, &outcome);

        assert_eq!(trashed, HashSet::from([Path::new("/shoot/a.NEF")]));
    }

    #[test]
    fn a_request_that_failed_as_a_whole_trashes_no_file() {
        let photos = [photo_files("a")];
        let outcome = Err(TrashError::Failed("no trash".into()));

        assert!(trashed_files(&photos, &outcome).is_empty());
    }

    #[test]
    fn a_request_that_failed_as_a_whole_fails_every_photo() {
        let photos = [photo_files("a"), photo_files("b")];
        let outcome = Err(TrashError::Failed("no trash".into()));

        let failures = failed_deletions(&photos, &outcome);

        assert_eq!(failures.len(), 2);
    }

    #[test]
    fn a_missing_companion_is_simply_absent_from_the_file_set() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_in(folder.path(), "a.NEF");

        let moves = rename_photo(&record, "renamed").unwrap();

        assert_eq!(moves.len(), 1);
        assert!(existing(folder.path(), "renamed.NEF"));
    }

    #[test]
    fn a_name_with_a_separator_is_rejected_before_anything_moves() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_in(folder.path(), "a.NEF");

        for base in ["../evil", "a/b", ".", "..", "  "] {
            assert!(rename_photo(&record, base).is_err(), "{base}");
        }

        assert!(existing(folder.path(), "a.NEF"));
    }

    fn write_files(folder: &Path, names: &[&str]) {
        for name in names {
            std::fs::write(folder.join(name), name.as_bytes()).unwrap();
        }
    }

    fn raw_with_jpeg_companion(folder: &Path, base: &str) -> ImageRecord {
        let mut record = photo_in(folder, &format!("{base}.NEF"));
        record.companion = Some(folder.join(format!("{base}.JPG")));
        record
    }

    fn sorted_names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn renaming_a_raw_and_jpeg_pair_onto_a_taken_name_suffixes_both_files() {
        let folder = tempfile::tempdir().unwrap();
        write_files(
            folder.path(),
            &[
                "DSC_0001.NEF",
                "DSC_0001.xmp",
                "DSC_0002.NEF",
                "DSC_0002.JPG",
            ],
        );
        let record = raw_with_jpeg_companion(folder.path(), "DSC_0002");

        rename_photo(&record, "DSC_0001").unwrap();

        assert_eq!(
            sorted_names(folder.path()),
            [
                "DSC_0001.NEF",
                "DSC_0001.xmp",
                "DSC_0001_1.JPG",
                "DSC_0001_1.NEF"
            ]
        );
    }

    #[test]
    fn renaming_a_jpeg_only_photo_onto_the_name_of_a_raw_photo_does_not_pair_them() {
        let folder = tempfile::tempdir().unwrap();
        write_files(
            folder.path(),
            &["DSC_0001.NEF", "DSC_0001.xmp", "DSC_0003.JPG"],
        );
        let record = photo_in(folder.path(), "DSC_0003.JPG");

        rename_photo(&record, "DSC_0001").unwrap();

        assert_eq!(
            sorted_names(folder.path()),
            ["DSC_0001.NEF", "DSC_0001.xmp", "DSC_0001_1.JPG"]
        );
    }

    #[test]
    fn a_rename_treats_a_name_taken_in_another_letter_case_as_taken() {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["dsc_0001.nef", "DSC_0003.JPG"]);
        let record = photo_in(folder.path(), "DSC_0003.JPG");

        rename_photo(&record, "DSC_0001").unwrap();

        assert_eq!(
            sorted_names(folder.path()),
            ["DSC_0001_1.JPG", "dsc_0001.nef"]
        );
    }

    #[test]
    fn a_rename_to_the_current_name_leaves_every_file_where_it_is() {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["a.NEF"]);
        let record = photo_with_companions(folder.path(), "a");
        let names_before = sorted_names(folder.path());

        let moves = rename_photo(&record, "a").unwrap();

        assert_eq!(sorted_names(folder.path()), names_before);
        assert_eq!(moves.len(), 4);
        assert!(moves.iter().all(|moved| moved.from == moved.to));
    }

    #[test]
    fn a_rename_that_only_changes_letter_case_is_not_suffixed() {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["a.NEF"]);
        let record = photo_with_companions(folder.path(), "a");

        rename_photo(&record, "A").unwrap();

        assert_eq!(
            sorted_names(folder.path()),
            ["A.NEF", "A.WAV", "A.jpg", "A.xmp"]
        );
    }

    #[test]
    fn undoing_a_suffixed_rename_puts_the_whole_photo_back() {
        let folder = tempfile::tempdir().unwrap();
        write_files(
            folder.path(),
            &[
                "DSC_0001.NEF",
                "DSC_0001.xmp",
                "DSC_0002.NEF",
                "DSC_0002.JPG",
            ],
        );
        let record = raw_with_jpeg_companion(folder.path(), "DSC_0002");
        let names_before = sorted_names(folder.path());

        let moves = rename_photo(&record, "DSC_0001").unwrap();
        rename_back(&moves).unwrap();

        assert_eq!(sorted_names(folder.path()), names_before);
    }

    #[test]
    fn moving_a_raw_and_jpeg_pair_next_to_a_raw_of_the_same_name_suffixes_both_files() {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["DSC_0001.NEF", "DSC_0001.JPG"]);
        let destination = tempfile::tempdir().unwrap();
        write_files(destination.path(), &["DSC_0001.NEF"]);
        let record = raw_with_jpeg_companion(folder.path(), "DSC_0001");

        move_photo(&record, destination.path()).unwrap();

        assert_eq!(
            sorted_names(destination.path()),
            ["DSC_0001.NEF", "DSC_0001_1.JPG", "DSC_0001_1.NEF"]
        );
    }

    #[test]
    fn moving_a_raw_with_its_sidecar_next_to_a_jpeg_of_the_same_name_does_not_pair_them() {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["DSC_0001.NEF", "DSC_0001.xmp"]);
        let destination = tempfile::tempdir().unwrap();
        write_files(destination.path(), &["DSC_0001.JPG"]);
        let record = photo_in(folder.path(), "DSC_0001.NEF");

        let moves = move_photo(&record, destination.path()).unwrap();

        assert_eq!(
            sorted_names(destination.path()),
            ["DSC_0001.JPG", "DSC_0001_1.NEF", "DSC_0001_1.xmp"]
        );
        rename_back(&moves).unwrap();
        assert_eq!(
            sorted_names(folder.path()),
            ["DSC_0001.NEF", "DSC_0001.xmp"]
        );
    }

    #[test]
    fn copying_a_raw_and_jpeg_pair_next_to_a_raw_of_the_same_name_suffixes_both_files() {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["DSC_0001.NEF", "DSC_0001.JPG"]);
        let destination = tempfile::tempdir().unwrap();
        write_files(destination.path(), &["DSC_0001.NEF"]);
        let record = raw_with_jpeg_companion(folder.path(), "DSC_0001");

        copy_photo(&record, destination.path()).unwrap();

        assert_eq!(
            sorted_names(destination.path()),
            ["DSC_0001.NEF", "DSC_0001_1.JPG", "DSC_0001_1.NEF"]
        );
        assert_eq!(
            sorted_names(folder.path()),
            ["DSC_0001.JPG", "DSC_0001.NEF"]
        );
    }

    #[test]
    fn copying_a_raw_with_its_sidecar_next_to_a_jpeg_of_the_same_name_does_not_pair_them() {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["DSC_0001.NEF", "DSC_0001.xmp"]);
        let destination = tempfile::tempdir().unwrap();
        write_files(destination.path(), &["DSC_0001.JPG"]);
        let record = photo_in(folder.path(), "DSC_0001.NEF");

        copy_photo(&record, destination.path()).unwrap();

        assert_eq!(
            sorted_names(destination.path()),
            ["DSC_0001.JPG", "DSC_0001_1.NEF", "DSC_0001_1.xmp"]
        );
    }

    const RAW_SIDECAR: &[u8] = b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"/>";

    fn video_beside_a_raw(folder: &Path) -> ImageRecord {
        std::fs::write(folder.join("a.NEF"), b"raw").unwrap();
        std::fs::write(folder.join("a.xmp"), RAW_SIDECAR).unwrap();
        std::fs::write(folder.join("a.MOV"), b"video").unwrap();
        photo_in(folder, "a.MOV")
    }

    fn raw_sidecar(folder: &Path) -> Vec<u8> {
        std::fs::read(folder.join("a.xmp")).unwrap()
    }

    fn rate(video: &Path) {
        let three_stars =
            photorig_meta::MetadataChange::of_rating(photorig_core::Rating::new(3).unwrap());
        photorig_meta::write_metadata_change(video, &three_stars).unwrap();
    }

    #[test]
    fn an_undone_move_gives_a_lone_picture_its_name_xmp_back() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["a.tif", "a.xmp"]);
        let record = photo_in(folder.path(), "a.tif");

        let moved = move_photos(
            std::slice::from_ref(&record),
            destination.path(),
            never_cancelled,
        );
        assert_eq!(sorted_names(destination.path()), ["a.tif", "a.xmp"]);
        undo_photos(&moved.placed, never_cancelled);

        assert_eq!(sorted_names(folder.path()), ["a.tif", "a.xmp"]);
    }

    #[test]
    fn two_photos_of_one_name_leave_each_other_their_sidecars() {
        for [first, second] in [["a.JPG", "a.HIF"], ["a.NEF", "a.tif"]] {
            let first_files = [first.to_owned(), "a.xmp".to_owned()];
            let second_files = [second.to_owned(), format!("{second}.xmp")];
            for (leaving, staying) in [(&first_files, &second_files), (&second_files, &first_files)]
            {
                let folder = tempfile::tempdir().unwrap();
                let destination = tempfile::tempdir().unwrap();
                write_files(folder.path(), &[first, second]);
                std::fs::write(folder.path().join("a.xmp"), RAW_SIDECAR).unwrap();
                rate(&folder.path().join(second));
                let record = photo_in(folder.path(), &leaving[0]);
                let mut both = [&first_files[..], &second_files[..]].concat();
                both.sort_unstable();

                assert_eq!(
                    photo_files_of(&record).files,
                    leaving.clone().map(|name| folder.path().join(name))
                );
                let moved = move_photos(
                    std::slice::from_ref(&record),
                    destination.path(),
                    never_cancelled,
                );
                assert_eq!(sorted_names(destination.path()), leaving);
                assert_eq!(sorted_names(folder.path()), staying);
                undo_photos(&moved.placed, never_cancelled);
                assert_eq!(sorted_names(folder.path()), both);

                rename_photo(&record, "b").unwrap();
                let renamed = leaving.clone().map(|name| name.replacen('a', "b", 1));
                let mut expected = [&staying[..], &renamed[..]].concat();
                expected.sort_unstable();
                assert_eq!(sorted_names(folder.path()), expected);
            }
        }
    }

    #[test]
    fn a_video_never_takes_the_sidecar_of_the_raw_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let video = video_beside_a_raw(folder.path());

        rate(&video.path);
        assert_eq!(raw_sidecar(folder.path()), RAW_SIDECAR);

        let renames = rename_photo(&video, "clip").unwrap();
        assert_eq!(
            sorted_names(folder.path()),
            ["a.NEF", "a.xmp", "clip.MOV", "clip.MOV.xmp"]
        );
        assert_eq!(raw_sidecar(folder.path()), RAW_SIDECAR);
        rename_back(&renames).unwrap();

        let moved = move_photos(
            std::slice::from_ref(&video),
            destination.path(),
            never_cancelled,
        );
        assert_eq!(sorted_names(destination.path()), ["a.MOV", "a.MOV.xmp"]);
        assert_eq!(raw_sidecar(folder.path()), RAW_SIDECAR);
        undo_photos(&moved.placed, never_cancelled);

        assert_eq!(
            sorted_names(folder.path()),
            ["a.MOV", "a.MOV.xmp", "a.NEF", "a.xmp"]
        );
        assert_eq!(raw_sidecar(folder.path()), RAW_SIDECAR);
        assert_eq!(
            photo_files_of(&video).files,
            ["a.MOV", "a.MOV.xmp"].map(|name| folder.path().join(name))
        );
    }

    #[test]
    fn undoing_a_move_keeps_a_sidecar_written_since_off_the_raw_left_behind() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let video = video_beside_a_raw(folder.path());
        let moved = move_photos(
            std::slice::from_ref(&video),
            destination.path(),
            never_cancelled,
        );
        rate(&destination.path().join("a.MOV"));

        let undone = undo_photos(&moved.placed, never_cancelled);

        let sidecar_written_since = MovedFile {
            from: folder.path().join("a.MOV.xmp"),
            to: destination.path().join("a.xmp"),
        };
        assert!(undone.moves().contains(&sidecar_written_since));
        assert_eq!(
            sorted_names(folder.path()),
            ["a.MOV", "a.MOV.xmp", "a.NEF", "a.xmp"]
        );
        assert_eq!(raw_sidecar(folder.path()), RAW_SIDECAR);
    }

    #[test]
    fn a_video_and_the_photo_of_its_name_are_still_named_alike_after_a_batch() {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["a.NEF", "a.xmp", "a.MOV", "a.MOV.xmp"]);
        let records = ["a.NEF", "a.MOV"].map(|name| photo_in(folder.path(), name));
        let rename_both = |records: &[ImageRecord], base: &str| {
            let plans: Vec<RenamePlan> = (records.iter())
                .map(|record| rename_plan(record, base))
                .collect();
            rename_photos(&plans, never_cancelled)
        };

        for base in ["a", "A"] {
            let outcome = rename_both(&records, base);
            assert_eq!(
                sorted_names(folder.path()),
                ["MOV", "MOV.xmp", "NEF", "xmp"].map(|extensions| format!("{base}.{extensions}"))
            );
            undo_photos(&outcome.placed, never_cancelled);
        }
        let destination = tempfile::tempdir().unwrap();
        write_files(destination.path(), &["a.JPG"]);
        move_photos(&records, destination.path(), never_cancelled);

        assert_eq!(
            sorted_names(destination.path()),
            ["a.JPG", "a_1.MOV", "a_1.MOV.xmp", "a_1.NEF", "a_1.xmp"]
        );
    }

    fn contents(folder: &Path, name: &str) -> String {
        std::fs::read_to_string(folder.join(name)).unwrap()
    }

    #[test]
    fn a_batch_that_cannot_rename_a_video_of_a_pair_overwrites_nothing_and_undo_restores_names() {
        let folder = tempfile::tempdir().unwrap();
        let names = ["a.MOV", "a.MOV.xmp", "a.NEF", "a.xmp"];
        write_files(folder.path(), &names);
        // A folder in the way of the video's sidecar, which the free names do not count.
        std::fs::create_dir(folder.path().join("x.MOV.xmp")).unwrap();
        let plans = ["a.NEF", "a.MOV"].map(|name| rename_plan(&photo_in(folder.path(), name), "x"));

        let outcome = rename_photos(&plans, never_cancelled);

        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(
            sorted_names(folder.path()),
            ["a.MOV", "a.MOV.xmp", "x.MOV.xmp", "x.NEF", "x.xmp"]
        );
        undo_photos(&outcome.placed, never_cancelled);
        assert_eq!(
            sorted_names(folder.path()),
            ["a.MOV", "a.MOV.xmp", "a.NEF", "a.xmp", "x.MOV.xmp"]
        );
        assert_eq!(names.map(|name| contents(folder.path(), name)), names);
    }

    fn move_only_a_video_leaving_its_sidecar(from: &Path, to: &Path) -> Result<(), FileOpError> {
        let is_leaving = from.with_file_name("a.MOV.xmp").exists()
            && from.extension().is_some_and(|extension| extension == "MOV");
        match is_leaving {
            true => move_file(from, to),
            false => Err(move_failure(
                from,
                to,
                std::io::Error::other("the drive was unplugged"),
            )),
        }
    }

    #[test]
    fn a_stranded_video_is_reported_and_its_still_can_still_be_moved_back() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["a.MOV", "a.MOV.xmp", "a.NEF", "a.xmp"]);
        let [raw, video] = ["a.NEF", "a.MOV"].map(|name| photo_in(folder.path(), name));
        let mut taken = TakenStems::in_folder(destination.path()).unwrap();
        let moved_raw = move_one_photo(&raw, destination.path(), &mut taken, move_file).unwrap();

        let failure = move_one_photo(
            &video,
            destination.path(),
            &mut taken,
            move_only_a_video_leaving_its_sidecar,
        )
        .unwrap_err();

        assert_eq!(
            failure.stranded(),
            [MovedFile {
                from: video.path.clone(),
                to: destination.path().join("a.MOV"),
            }]
        );
        undo_photos(&[moved_raw], never_cancelled);
        assert_eq!(sorted_names(folder.path()), ["a.MOV.xmp", "a.NEF", "a.xmp"]);
        assert_eq!(sorted_names(destination.path()), ["a.MOV"]);
        assert_eq!(contents(destination.path(), "a.MOV"), "a.MOV");
    }

    fn set_modified_long_ago(path: &Path) {
        let long_ago =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1e9 as u64);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
    }

    #[test]
    fn a_cross_drive_move_lands_the_same_bytes_and_time_and_removes_the_original() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = folder.path().join("a.NEF");
        std::fs::write(&from, b"raw bytes").unwrap();
        set_modified_long_ago(&from);
        let modified_before = std::fs::metadata(&from).unwrap().modified().unwrap();
        let to = destination.path().join("a.NEF");

        move_file_across_drives(&from, &to).unwrap();

        assert_eq!(std::fs::read(&to).unwrap(), b"raw bytes");
        assert_eq!(
            std::fs::metadata(&to).unwrap().modified().unwrap(),
            modified_before
        );
        assert!(!from.exists());
        assert_eq!(sorted_names(destination.path()), ["a.NEF"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_cross_drive_move_keeps_the_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = folder.path().join("a.NEF");
        std::fs::write(&from, b"raw").unwrap();
        std::fs::set_permissions(&from, std::fs::Permissions::from_mode(0o640)).unwrap();
        let to = destination.path().join("a.NEF");

        move_file_across_drives(&from, &to).unwrap();

        let mode = std::fs::metadata(&to).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }

    #[test]
    fn a_cross_drive_move_that_cannot_copy_keeps_the_original_and_leaves_no_partial_file() {
        let folder = tempfile::tempdir().unwrap();
        let from = folder.path().join("a.NEF");
        std::fs::write(&from, b"raw bytes").unwrap();
        let missing_folder = folder.path().join("no-such-folder");
        let to = missing_folder.join("a.NEF");

        let failure = move_file_across_drives(&from, &to).unwrap_err();

        assert!(matches!(failure, FileOpError::Move { .. }));
        assert_eq!(std::fs::read(&from).unwrap(), b"raw bytes");
        assert!(!missing_folder.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_cross_drive_move_into_a_read_only_folder_keeps_the_original_and_leaves_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = folder.path().join("a.NEF");
        std::fs::write(&from, b"raw bytes").unwrap();
        let read_only = std::fs::Permissions::from_mode(0o555);
        std::fs::set_permissions(destination.path(), read_only).unwrap();
        let running_as_root = std::fs::write(destination.path().join("probe"), b"").is_ok();

        let outcome = move_file_across_drives(&from, &destination.path().join("a.NEF"));

        std::fs::set_permissions(destination.path(), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        if running_as_root {
            return;
        }
        assert!(outcome.is_err());
        assert_eq!(std::fs::read(&from).unwrap(), b"raw bytes");
        assert!(sorted_names(destination.path()).is_empty());
    }

    #[test]
    fn a_cross_drive_move_never_overwrites_a_file_that_appeared_at_the_final_name() {
        let folder = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let from = folder.path().join("a.NEF");
        std::fs::write(&from, b"mine").unwrap();
        let to = destination.path().join("a.NEF");
        std::fs::write(&to, b"appeared meanwhile").unwrap();

        let failure = move_file_across_drives(&from, &to).unwrap_err();

        assert!(matches!(failure, FileOpError::NameTakenMeanwhile { .. }));
        assert_eq!(std::fs::read(&to).unwrap(), b"appeared meanwhile");
        assert_eq!(std::fs::read(&from).unwrap(), b"mine");
        assert_eq!(sorted_names(destination.path()), ["a.NEF"]);
    }

    #[test]
    fn a_copy_that_fails_leaves_no_file_at_the_final_name() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        std::fs::remove_file(folder.path().join("a.WAV")).unwrap();
        let destination = tempfile::tempdir().unwrap();

        let failure = copy_photo(&record, destination.path()).unwrap_err();

        assert!(matches!(failure, FileOpError::Copy { .. }));
        assert!(sorted_names(destination.path()).is_empty());
    }

    #[test]
    fn a_copy_matches_the_original_byte_for_byte() {
        let folder = tempfile::tempdir().unwrap();
        let content: Vec<u8> = (0..200_000u32).map(|number| number as u8).collect();
        std::fs::write(folder.path().join("a.NEF"), &content).unwrap();
        let record = photo_in(folder.path(), "a.NEF");
        let destination = tempfile::tempdir().unwrap();

        copy_photo(&record, destination.path()).unwrap();

        assert_eq!(
            std::fs::read(destination.path().join("a.NEF")).unwrap(),
            content
        );
        assert_eq!(sorted_names(destination.path()), ["a.NEF"]);
    }

    fn move_across_drives_but_fail_on_the_sidecar(
        from: &Path,
        to: &Path,
    ) -> Result<(), FileOpError> {
        match from.extension().is_some_and(|extension| extension == "xmp") {
            true => Err(FileOpError::Move {
                from: from.to_owned(),
                to: to.to_owned(),
                source: std::io::Error::other("the drive was unplugged"),
            }),
            false => move_file_across_drives(from, to),
        }
    }

    #[test]
    fn a_cross_drive_move_of_a_set_that_fails_on_the_last_file_puts_the_whole_set_back() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();
        let names_before = sorted_names(folder.path());

        let failure = move_photo_using(
            &record,
            destination.path(),
            move_across_drives_but_fail_on_the_sidecar,
        )
        .unwrap_err();

        assert!(matches!(failure, FileOpError::Move { .. }));
        assert_eq!(sorted_names(folder.path()), names_before);
        assert!(sorted_names(destination.path()).is_empty());
        assert_eq!(std::fs::read(folder.path().join("a.NEF")).unwrap(), b"raw");
    }

    #[cfg(unix)]
    #[test]
    fn a_cross_drive_move_of_a_set_whose_originals_cannot_be_deleted_changes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();
        let names_before = sorted_names(folder.path());
        let read_only = std::fs::Permissions::from_mode(0o555);
        std::fs::set_permissions(folder.path(), read_only).unwrap();
        let running_as_root = std::fs::write(folder.path().join("probe"), b"").is_ok();

        let outcome = move_photo_using(&record, destination.path(), move_file_across_drives);

        std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        if running_as_root {
            return;
        }
        assert!(outcome.is_err());
        assert_eq!(sorted_names(folder.path()), names_before);
        assert!(sorted_names(destination.path()).is_empty());
    }

    fn move_across_drives_but_fail_to_sync_the_sidecar_folder(
        from: &Path,
        to: &Path,
    ) -> Result<(), FileOpError> {
        let sync_folder: durable_copy::SyncFolder =
            match from.extension().is_some_and(|extension| extension == "xmp") {
                true => |_| Err(std::io::Error::other("the drive stopped answering").into()),
                false => |_| Ok(()),
            };
        durable_copy::move_durably_syncing_with(from, to, sync_folder)
            .map_err(|failure| move_error(from, to, failure))
    }

    #[test]
    fn a_cross_drive_move_of_a_set_whose_last_folder_sync_fails_puts_the_whole_set_back() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();
        let names_before = sorted_names(folder.path());

        let failure = move_photo_using(
            &record,
            destination.path(),
            move_across_drives_but_fail_to_sync_the_sidecar_folder,
        )
        .unwrap_err();

        assert!(failure.to_string().contains("cannot move"));
        assert_eq!(sorted_names(folder.path()), names_before);
        assert!(sorted_names(destination.path()).is_empty());
        assert_eq!(std::fs::read(folder.path().join("a.NEF")).unwrap(), b"raw");
    }

    fn never_cancelled(_: usize, _: &Path) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn cancelled_after(photos: usize) -> impl FnMut(usize, &Path) -> ControlFlow<()> {
        move |position, _| match position < photos {
            true => ControlFlow::Continue(()),
            false => ControlFlow::Break(()),
        }
    }

    fn rename_plan(record: &ImageRecord, new_base: &str) -> RenamePlan {
        RenamePlan {
            record: record.clone(),
            new_base: new_base.to_owned(),
        }
    }

    fn folder_of_photos(names: &[&str]) -> (tempfile::TempDir, Vec<ImageRecord>) {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), names);
        let records = names
            .iter()
            .map(|name| photo_in(folder.path(), name))
            .collect();
        (folder, records)
    }

    #[test]
    fn a_stem_is_taken_by_any_file_in_the_folder_whatever_its_letter_case() {
        let folder = tempfile::tempdir().unwrap();
        write_files(folder.path(), &["DSC_0001.NEF", "dsc_0002.jpg"]);

        let taken = TakenStems::in_folder(folder.path()).unwrap();

        assert_eq!(taken.first_free_base("dsc_0001"), "dsc_0001_1");
        assert_eq!(taken.first_free_base("DSC_0002"), "DSC_0002_1");
        assert_eq!(taken.first_free_base("DSC_0003"), "DSC_0003");
    }

    #[test]
    fn taking_a_stem_numbers_past_every_suffix_already_taken() {
        let folder = tempfile::tempdir().unwrap();
        let mut taken = TakenStems::in_folder(folder.path()).unwrap();

        taken.take(Path::new("a.NEF"));
        taken.take(Path::new("a_1.NEF"));
        taken.take(Path::new("a_2.JPG"));

        assert_eq!(taken.first_free_base("a"), "a_3");
    }

    #[test]
    fn a_folder_inside_the_listed_folder_does_not_take_its_name() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("a")).unwrap();

        let taken = TakenStems::in_folder(folder.path()).unwrap();

        assert_eq!(taken.first_free_base("a"), "a");
    }

    #[test]
    fn a_stem_stays_taken_until_every_file_that_holds_it_is_released() {
        let mut taken = TakenStems::default();
        taken.take(Path::new("a.NEF"));
        taken.take(Path::new("A.jpg"));

        assert!(taken.release(Path::new("a.NEF")));
        assert_eq!(taken.first_free_base("a"), "a_1");
        assert!(taken.release(Path::new("a.jpg")));
        assert_eq!(taken.first_free_base("a"), "a");
    }

    #[test]
    fn releasing_a_file_that_was_never_taken_changes_nothing() {
        let mut taken = TakenStems::default();
        taken.take(Path::new("b.NEF"));

        assert!(!taken.release(Path::new("a.NEF")));

        assert_eq!(taken.first_free_base("b"), "b_1");
    }

    #[test]
    fn listing_a_folder_that_is_missing_fails_naming_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let missing = folder.path().join("gone");

        let failure = TakenStems::in_folder(&missing).unwrap_err();

        assert!(matches!(failure, FileOpError::ListFolder { path, .. } if path == missing));
    }

    #[test]
    fn copying_photos_numbers_clashes_between_photos_of_the_same_batch() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        write_files(first.path(), &["a.NEF"]);
        write_files(second.path(), &["a.NEF"]);
        let records = [
            photo_in(first.path(), "a.NEF"),
            photo_in(second.path(), "a.NEF"),
        ];
        let destination = tempfile::tempdir().unwrap();

        let outcome = copy_photos(&records, destination.path(), |_| Ok(()), never_cancelled);

        assert_eq!(outcome.placed.len(), 2);
        assert!(outcome.failures.is_empty() && !outcome.cancelled);
        assert_eq!(sorted_names(destination.path()), ["a.NEF", "a_1.NEF"]);
    }

    #[test]
    fn moving_photos_keeps_the_names_already_in_the_destination_and_reports_every_file() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF", "c.NEF"]);
        let destination = tempfile::tempdir().unwrap();
        write_files(destination.path(), &["b.NEF"]);

        let outcome = move_photos(&records, destination.path(), never_cancelled);

        assert_eq!(
            sorted_names(destination.path()),
            ["a.NEF", "b.NEF", "b_1.NEF", "c.NEF"]
        );
        assert!(sorted_names(folder.path()).is_empty());
        assert_eq!(outcome.moves().len(), 3);
    }

    #[test]
    fn a_batch_cancelled_before_the_first_photo_places_nothing() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF"]);
        let destination = tempfile::tempdir().unwrap();

        let outcome = copy_photos(&records, destination.path(), |_| Ok(()), cancelled_after(0));

        assert!(outcome.cancelled);
        assert!(outcome.placed.is_empty() && outcome.failures.is_empty());
        assert!(sorted_names(destination.path()).is_empty());
        assert_eq!(sorted_names(folder.path()), ["a.NEF", "b.NEF"]);
    }

    #[test]
    fn a_move_cancelled_after_one_photo_keeps_that_photo_and_leaves_the_rest() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF", "c.NEF"]);
        let destination = tempfile::tempdir().unwrap();

        let outcome = move_photos(&records, destination.path(), cancelled_after(1));

        assert!(outcome.cancelled);
        assert_eq!(outcome.placed.len(), 1);
        assert_eq!(outcome.placed[0].photo, folder.path().join("a.NEF"));
        assert_eq!(sorted_names(destination.path()), ["a.NEF"]);
        assert_eq!(sorted_names(folder.path()), ["b.NEF", "c.NEF"]);
    }

    #[test]
    fn undoing_a_move_puts_every_photo_back_and_reports_each_one() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF"]);
        let destination = tempfile::tempdir().unwrap();
        let moved = move_photos(&records, destination.path(), never_cancelled);

        let undone = undo_photos(&moved.placed, never_cancelled);

        assert_eq!(undone.placed.len(), 2);
        assert!(undone.failures.is_empty() && !undone.cancelled);
        assert_eq!(sorted_names(folder.path()), ["a.NEF", "b.NEF"]);
        assert!(sorted_names(destination.path()).is_empty());
    }

    #[test]
    fn undoing_a_batch_cancelled_midway_undoes_the_latest_photos_first() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF", "c.NEF"]);
        let destination = tempfile::tempdir().unwrap();
        let moved = move_photos(&records, destination.path(), never_cancelled);

        let undone = undo_photos(&moved.placed, cancelled_after(1));

        assert!(undone.cancelled);
        assert_eq!(undone.placed.len(), 1);
        assert_eq!(undone.placed[0].photo, folder.path().join("c.NEF"));
        assert_eq!(sorted_names(folder.path()), ["c.NEF"]);
        assert_eq!(sorted_names(destination.path()), ["a.NEF", "b.NEF"]);
    }

    #[test]
    fn a_photo_that_cannot_be_fully_undone_is_left_exactly_as_it_was_moved() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();
        let moved = move_photos(&[record], destination.path(), never_cancelled);
        std::fs::remove_file(destination.path().join("a.NEF")).unwrap();

        let undone = undo_photos(&moved.placed, never_cancelled);

        assert!(undone.placed.is_empty());
        assert_eq!(undone.failures.len(), 1);
        assert_eq!(
            sorted_names(destination.path()),
            ["a.WAV", "a.jpg", "a.xmp"]
        );
        assert!(sorted_names(folder.path()).is_empty());
    }

    #[test]
    fn a_rename_cancelled_after_one_photo_keeps_that_photo_renamed() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF"]);
        let plans = [rename_plan(&records[0], "x"), rename_plan(&records[1], "y")];

        let outcome = rename_photos(&plans, cancelled_after(1));

        assert!(outcome.cancelled);
        assert_eq!(outcome.placed.len(), 1);
        assert_eq!(sorted_names(folder.path()), ["b.NEF", "x.NEF"]);
    }

    #[test]
    fn the_hook_before_each_photo_is_told_its_position_and_path() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF"]);
        let destination = tempfile::tempdir().unwrap();
        let mut announced = Vec::new();

        copy_photos(
            &records,
            destination.path(),
            |_| Ok(()),
            |position, photo| {
                announced.push((position, photo.to_owned()));
                ControlFlow::Continue(())
            },
        );

        assert_eq!(
            announced,
            [
                (0, folder.path().join("a.NEF")),
                (1, folder.path().join("b.NEF"))
            ]
        );
    }

    #[test]
    fn a_photo_that_fails_is_reported_and_the_batch_carries_on() {
        let (_folder, records) = folder_of_photos(&["a.NEF", "b.NEF", "c.NEF"]);
        std::fs::remove_file(&records[1].path).unwrap();
        let destination = tempfile::tempdir().unwrap();

        let outcome = copy_photos(&records, destination.path(), |_| Ok(()), never_cancelled);

        assert_eq!(outcome.placed.len(), 2);
        assert_eq!(outcome.failures.len(), 1);
        assert!(!outcome.cancelled);
        assert_eq!(sorted_names(destination.path()), ["a.NEF", "c.NEF"]);
    }

    #[test]
    fn a_batch_into_a_folder_that_cannot_be_listed_fails_once_and_places_nothing() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF"]);
        let missing = folder.path().join("gone");

        let outcome = move_photos(&records, &missing, never_cancelled);

        assert!(outcome.placed.is_empty() && !outcome.cancelled);
        assert!(matches!(
            outcome.failures.as_slice(),
            [FileOpError::ListFolder { .. }]
        ));
        assert_eq!(sorted_names(folder.path()), ["a.NEF", "b.NEF"]);
    }

    #[test]
    fn renaming_several_photos_to_one_name_numbers_them_in_order() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF", "c.NEF"]);
        let plans = records.iter().map(|record| rename_plan(record, "shoot"));

        let outcome = rename_photos(&plans.collect::<Vec<_>>(), never_cancelled);

        assert_eq!(outcome.placed.len(), 3);
        assert_eq!(
            sorted_names(folder.path()),
            ["shoot.NEF", "shoot_1.NEF", "shoot_2.NEF"]
        );
    }

    #[test]
    fn renaming_photos_into_each_others_names_never_overwrites_a_file() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF"]);
        let plans = [rename_plan(&records[0], "b"), rename_plan(&records[1], "a")];

        rename_photos(&plans, never_cancelled);

        assert_eq!(sorted_names(folder.path()), ["a.NEF", "b_1.NEF"]);
        assert_eq!(
            std::fs::read(folder.path().join("a.NEF")).unwrap(),
            b"b.NEF"
        );
        assert_eq!(
            std::fs::read(folder.path().join("b_1.NEF")).unwrap(),
            b"a.NEF"
        );
    }

    #[test]
    fn a_rename_that_fails_leaves_its_name_taken_for_the_photos_after_it() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF"]);
        let mut with_missing_companion = records[0].clone();
        with_missing_companion.companion = Some(folder.path().join("a.JPG"));
        let plans = [
            rename_plan(&with_missing_companion, "x"),
            rename_plan(&records[1], "a"),
        ];

        let outcome = rename_photos(&plans, never_cancelled);

        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(sorted_names(folder.path()), ["a.NEF", "a_1.NEF"]);
        assert_eq!(
            std::fs::read(folder.path().join("a.NEF")).unwrap(),
            b"a.NEF"
        );
    }

    #[test]
    fn renaming_photos_of_different_folders_checks_each_folder_on_its_own() {
        let (first, first_records) = folder_of_photos(&["a.NEF"]);
        let (second, second_records) = folder_of_photos(&["b.NEF", "x.NEF"]);
        let plans = [
            rename_plan(&first_records[0], "x"),
            rename_plan(&second_records[0], "x"),
        ];

        rename_photos(&plans, never_cancelled);

        assert_eq!(sorted_names(first.path()), ["x.NEF"]);
        assert_eq!(sorted_names(second.path()), ["x.NEF", "x_1.NEF"]);
    }

    #[test]
    fn a_rename_with_an_unsafe_name_fails_that_photo_and_the_batch_carries_on() {
        let (folder, records) = folder_of_photos(&["a.NEF", "b.NEF"]);
        let plans = [
            rename_plan(&records[0], "../evil"),
            rename_plan(&records[1], "fine"),
        ];

        let outcome = rename_photos(&plans, never_cancelled);

        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(sorted_names(folder.path()), ["a.NEF", "fine.NEF"]);
    }
}
