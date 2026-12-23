use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::IngestError;
use crate::claim::candidate_stems;
use crate::destination::file_path;
use crate::filters::IngestFilters;
use crate::ledger::{FileKey, IngestedFile, Ledger};
use crate::listing::{FileKind, Shot, SourceFile};

pub(crate) const DESTINATION: usize = 0;
pub(crate) const BACKUP: usize = 1;

// FAT stores modification times in steps of two seconds.
const MODIFICATION_TIME_TOLERANCE: Duration = Duration::from_secs(2);
// Editors write metadata into DNG itself, unlike the other raw formats.
const EDITABLE_RAW_EXTENSION: &str = "dng";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Standing {
    #[default]
    New,
    Ingested {
        in_destination: bool,
        in_backup: bool,
    },
    Unreadable,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FileWork {
    pub(crate) to_destination: bool,
    pub(crate) to_backup: bool,
    pub(crate) is_missing: bool,
}

impl FileWork {
    pub(crate) fn of(standing: Standing, filters: &IngestFilters) -> Self {
        let everywhere = Self {
            to_destination: true,
            to_backup: true,
            is_missing: false,
        };
        match standing {
            _ if !filters.skip_ingested => everywhere,
            Standing::New => everywhere,
            Standing::Unreadable => Self::default(),
            Standing::Ingested {
                in_destination,
                in_backup,
            } => Self {
                to_destination: !in_destination && filters.copy_missing,
                to_backup: !in_backup,
                is_missing: !in_destination && !filters.copy_missing,
            },
        }
    }

    pub(crate) fn writes(self) -> bool {
        self.to_destination || self.to_backup
    }

    pub(crate) fn writes_to(self, root: usize) -> bool {
        match root {
            DESTINATION => self.to_destination,
            _ => self.to_backup,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CheckedFile {
    pub(crate) standing: Standing,
    pub(crate) path_in_destination: Option<PathBuf>,
    pub(crate) path_in_backup: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ShotCheck {
    pub(crate) files: Vec<CheckedFile>,
    // The name the ledger last gave the shot, while nothing else has been written under it.
    pub(crate) recorded_stem: Option<String>,
    unreadable: Option<(PathBuf, String)>,
}

impl ShotCheck {
    pub(crate) fn unchecked(file_count: usize) -> Self {
        Self {
            files: vec![CheckedFile::default(); file_count],
            ..Self::default()
        }
    }

    fn unreadable(file_count: usize, path: PathBuf, reason: String) -> Self {
        let unreadable = CheckedFile {
            standing: Standing::Unreadable,
            ..CheckedFile::default()
        };
        Self {
            files: vec![unreadable; file_count],
            recorded_stem: None,
            unreadable: Some((path, reason)),
        }
    }

    pub(crate) fn failure(&self) -> Option<IngestError> {
        let (path, reason) = self.unreadable.clone()?;
        Some(IngestError::CheckCopy { path, reason })
    }
}

pub(crate) struct CopyCheck<'a> {
    ledger: &'a Ledger,
    roots: &'a [PathBuf],
    // Each folder's names by their lowercase form, so it is listed once for all its files.
    folders: HashMap<PathBuf, HashMap<String, Vec<OsString>>>,
}

struct IngestedCardFile<'a> {
    shot: &'a Shot,
    source: &'a SourceFile,
    ingested: IngestedFile,
    is_name_shared: bool,
}

impl<'a> CopyCheck<'a> {
    pub(crate) fn new(ledger: &'a Ledger, roots: &'a [PathBuf]) -> Self {
        Self {
            ledger,
            roots,
            folders: HashMap::new(),
        }
    }

    pub(crate) fn check(
        &mut self,
        shot: &Shot,
        keys: &[FileKey],
    ) -> Result<ShotCheck, IngestError> {
        match self.check_each_file(shot, keys) {
            Err(IngestError::CheckCopy { path, reason }) => {
                Ok(ShotCheck::unreadable(keys.len(), path, reason))
            }
            checked => checked,
        }
    }

    fn check_each_file(&mut self, shot: &Shot, keys: &[FileKey]) -> Result<ShotCheck, IngestError> {
        let mut check = ShotCheck::default();
        for (source, key) in shot.files().zip(keys) {
            let Some(ingested) = self.ledger.find_ingested(key)? else {
                check.files.push(CheckedFile::default());
                continue;
            };
            let is_name_shared = self
                .ledger
                .is_stem_owned_by_other_files(&ingested.destination_stem, keys)?;
            if !ingested.is_displaced && !is_name_shared && check.recorded_stem.is_none() {
                check.recorded_stem = Some(ingested.destination_stem.clone());
            }
            check
                .files
                .push(self.check_ingested_file(&IngestedCardFile {
                    shot,
                    source,
                    ingested,
                    is_name_shared,
                })?);
        }
        Ok(check)
    }

    fn check_ingested_file(&mut self, file: &IngestedCardFile) -> Result<CheckedFile, IngestError> {
        let recorded_place = self.place_below_destination(file);
        let path_in_destination = match &recorded_place {
            Some(place) if !file.ingested.is_displaced => {
                self.find_copy(file, DESTINATION, place)?
            }
            _ => None,
        };
        let has_backup = self.roots.len() > BACKUP;
        let path_in_backup = match path_in_destination.as_ref().or(recorded_place.as_ref()) {
            Some(place) if has_backup => self.find_in_backup(file, place)?,
            _ => None,
        };
        Ok(CheckedFile {
            standing: Standing::Ingested {
                in_destination: path_in_destination.is_some(),
                in_backup: !has_backup || path_in_backup.is_some(),
            },
            path_in_destination,
            path_in_backup,
        })
    }

    fn place_below_destination(&self, file: &IngestedCardFile) -> Option<PathBuf> {
        let destination = self.roots[DESTINATION].to_string_lossy().to_lowercase();
        let below = Path::new(&file.ingested.destination_stem)
            .strip_prefix(destination)
            .ok()?;
        let mut name = below.file_name()?.to_string_lossy().into_owned();
        let extension = file
            .shot
            .extension_in_destination(file.source)
            .to_lowercase();
        // A streamed file's stem already ends in its extension.
        if file.shot.is_photo() && !extension.is_empty() {
            name = format!("{name}.{extension}");
        }
        Some(below.with_file_name(name))
    }

    // A backup that already held another file under the name has this one under a suffixed name.
    fn find_in_backup(
        &mut self,
        file: &IngestedCardFile,
        place: &Path,
    ) -> Result<Option<PathBuf>, IngestError> {
        let extension = file
            .shot
            .extension_in_destination(file.source)
            .to_lowercase();
        // A picture's sidecar keeps both its extensions behind the suffix.
        let stem = extension.split('.').fold(place.as_os_str(), |name, _| {
            Path::new(name).file_stem().unwrap_or_default()
        });
        let stem = stem.to_string_lossy();
        let folder = place.parent().unwrap_or(Path::new(""));
        for candidate in candidate_stems(&stem) {
            let candidate_place = file_path(folder, &candidate, &extension);
            let found = self.find_copy(file, BACKUP, &candidate_place)?;
            if found.is_some() {
                return Ok(found);
            }
            if self
                .files_ignoring_case(BACKUP, &candidate_place)?
                .is_empty()
            {
                break;
            }
        }
        Ok(None)
    }

    fn find_copy(
        &mut self,
        file: &IngestedCardFile,
        root: usize,
        place: &Path,
    ) -> Result<Option<PathBuf>, IngestError> {
        for (relative_path, on_disk) in self.files_ignoring_case(root, place)? {
            if !has_its_size(file, root, on_disk.len()) {
                continue;
            }
            let path = self.roots[root].join(&relative_path);
            if !must_keep_the_cards_time(file, root)
                || keeps_the_time_of(file.source, &on_disk, &path)?
            {
                return Ok(Some(relative_path));
            }
        }
        Ok(None)
    }

    fn files_ignoring_case(
        &mut self,
        root: usize,
        place: &Path,
    ) -> Result<Vec<(PathBuf, Metadata)>, IngestError> {
        let root = &self.roots[root];
        let mut matches = vec![PathBuf::new()];
        for part in place.components() {
            let part = part.as_os_str().to_string_lossy().to_lowercase();
            let mut children = Vec::new();
            for parent in &matches {
                let folder = root.join(parent);
                if !self.folders.contains_key(&folder) {
                    let names = list_names(&folder)?;
                    self.folders.insert(folder.clone(), names);
                }
                let spellings = self.folders[&folder].get(&part).into_iter().flatten();
                children.extend(spellings.map(|spelling| parent.join(spelling)));
            }
            matches = children;
        }
        // HFS+ lists names decomposed, so only the file system can match a non-ASCII one.
        if matches.is_empty() && !place.as_os_str().is_ascii() {
            matches.push(place.to_owned());
        }
        let mut files = Vec::new();
        for relative_path in matches {
            let path = root.join(&relative_path);
            match fs::metadata(&path) {
                Ok(on_disk) if on_disk.is_file() => files.push((relative_path, on_disk)),
                Ok(_) => {}
                Err(failure) if failure.kind() == io::ErrorKind::NotFound => {}
                Err(failure) => return Err(check_failure(&path, &failure)),
            }
        }
        Ok(files)
    }
}

fn has_its_size(file: &IngestedCardFile, root: usize, size: u64) -> bool {
    match (root, file.ingested.backup_size) {
        (BACKUP, Some(backup_size)) => size == backup_size,
        _ => size == file.source.size || (can_be_rewritten(file.source) && size > 0),
    }
}

// A template rewrites some files while copying, and people edit them and sidecars afterwards.
fn can_be_rewritten(source: &SourceFile) -> bool {
    match source.kind {
        FileKind::CardSidecar | FileKind::Jpeg | FileKind::Heif | FileKind::OtherPhoto => true,
        FileKind::Raw => source
            .extension()
            .eq_ignore_ascii_case(EDITABLE_RAW_EXTENSION),
        FileKind::VoiceMemo | FileKind::Video | FileKind::Other => false,
    }
}

// Where only the card's time can tell this file from another one under its name.
fn must_keep_the_cards_time(file: &IngestedCardFile, root: usize) -> bool {
    match file.source.kind {
        // A merged sidecar is written anew, so its time says nothing once its size is known.
        FileKind::CardSidecar => {
            file.is_name_shared && (root == DESTINATION || file.ingested.backup_size.is_none())
        }
        _ => root != DESTINATION || file.is_name_shared,
    }
}

fn keeps_the_time_of(
    source: &SourceFile,
    on_disk: &Metadata,
    path: &Path,
) -> Result<bool, IngestError> {
    let modified = on_disk
        .modified()
        .map_err(|failure| check_failure(path, &failure))?;
    let apart = modified
        .duration_since(source.modified)
        .unwrap_or_else(|earlier| earlier.duration());
    Ok(apart <= MODIFICATION_TIME_TOLERANCE)
}

// A folder that does not exist holds nothing; one that cannot be read is an error.
fn list_names(folder: &Path) -> Result<HashMap<String, Vec<OsString>>, IngestError> {
    let mut names: HashMap<String, Vec<OsString>> = HashMap::new();
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => return Ok(names),
        Err(failure) => return Err(check_failure(folder, &failure)),
    };
    for entry in entries {
        let name = entry
            .map_err(|failure| check_failure(folder, &failure))?
            .file_name();
        names
            .entry(name.to_string_lossy().to_lowercase())
            .or_default()
            .push(name);
    }
    Ok(names)
}

fn check_failure(path: &Path, failure: &io::Error) -> IngestError {
    IngestError::CheckCopy {
        path: path.to_owned(),
        reason: failure.to_string(),
    }
}
