use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, LazyLock, Mutex, PoisonError};

use chrono::NaiveDateTime;
use photorig_core::ImageRecord;
use photorig_preview::RawInfo;

use crate::IngestError;
use crate::capture::read_header_facts;
use crate::claim::{StemState, stem_key};
use crate::copy::{CopyContext, PendingShot};
use crate::destination::{Target, file_path, inspect_stem};
use crate::identity::ShotIdentity;
use crate::ledger::ShotPlace;
use crate::listing::{FileKind, Shot, VOICE_MEMO_EXTENSIONS, kind_of};
use crate::presence::{DESTINATION, Standing};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Half {
    Raw,
    // The JPEG or HEIF the camera made of it.
    Developed,
}

impl Half {
    fn of(kind: FileKind) -> Option<Self> {
        match kind {
            FileKind::Raw => Some(Self::Raw),
            FileKind::Jpeg | FileKind::Heif => Some(Self::Developed),
            FileKind::OtherPhoto
            | FileKind::VoiceMemo
            | FileKind::CardSidecar
            | FileKind::Video
            | FileKind::Other => None,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Raw => Self::Developed,
            Self::Developed => Self::Raw,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LoneHalf {
    pub(crate) identity: ShotIdentity,
    pub(crate) half: Half,
}

pub(crate) fn lone_half(shot: &Shot, info: Option<&RawInfo>) -> Option<LoneHalf> {
    if shot.companion.is_some() {
        return None;
    }
    Some(LoneHalf {
        half: Half::of(shot.primary.kind)?,
        identity: ShotIdentity::of(&shot.primary.stem(), info?)?,
    })
}

// Only shots bound for one destination can be halves of one picture.
type TurnKey = (PathBuf, String, NaiveDateTime);

static TURNS_TAKEN: LazyLock<(Mutex<HashSet<TurnKey>>, Condvar)> = LazyLock::new(Default::default);

// While it is held, no other card writes a file that could be this one's partner: the second half
// finds the first on disk and in the ledger, however close behind it comes.
pub(crate) struct Turn(TurnKey);

pub(crate) fn wait_for_turn(destination: &Path, lone: &LoneHalf) -> Turn {
    let key = (
        destination.to_owned(),
        lone.identity.card_stem.clone(),
        lone.identity.captured,
    );
    let (taken, freed) = &*TURNS_TAKEN;
    let mut taken = taken.lock().unwrap_or_else(PoisonError::into_inner);
    while taken.contains(&key) {
        taken = freed.wait(taken).unwrap_or_else(PoisonError::into_inner);
    }
    taken.insert(key.clone());
    Turn(key)
}

impl Drop for Turn {
    fn drop(&mut self) {
        let (taken, freed) = &*TURNS_TAKEN;
        taken
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
        freed.notify_all();
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PartnerPlace {
    pub(crate) place: ShotPlace,
    pub(crate) stem_key: String,
    pub(crate) partner: PathBuf,
}

pub(crate) fn places_a_partner_stands_at(
    context: &CopyContext,
    pending: &PendingShot,
    lone: &LoneHalf,
) -> Result<Vec<PartnerPlace>, IngestError> {
    if !is_new_to_every_folder(pending) {
        return Ok(Vec::new());
    }
    let recorded = context
        .ledger
        .places_of_shots(&lone.identity.card_stem, lone.identity.captured)?;
    let proven = recorded.into_iter().filter_map(|place| {
        let partner = proven_partner(&context.settings.roots, &place, lone)?;
        let stem_key = stem_key(
            &context.settings.roots[DESTINATION],
            &place.folder,
            &place.stem,
        );
        Some(PartnerPlace {
            place,
            stem_key,
            partner,
        })
    });
    Ok(proven.collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Partner {
    pub(crate) path: PathBuf,
    pub(crate) is_the_cameras_jpeg: bool,
}

pub(crate) fn partner_as_it_stands(
    context: &CopyContext,
    partner: &PartnerPlace,
) -> Result<Partner, IngestError> {
    let path = &partner.partner;
    let recorded = context.ledger.files_recorded_at(&partner.stem_key)?;
    let is_untouched = path.metadata().is_ok_and(|found| {
        found.modified().is_ok_and(|modified| {
            recorded.iter().any(|file| {
                kind_of(file.relative_path()) == FileKind::Jpeg
                    && file.describes(found.len(), modified)
            })
        })
    });
    Ok(Partner {
        path: path.clone(),
        is_the_cameras_jpeg: kind_of(path) == FileKind::Jpeg && is_untouched,
    })
}

// A file that was ingested before goes back where it was, partner or none.
fn is_new_to_every_folder(pending: &PendingShot) -> bool {
    pending
        .check
        .files
        .iter()
        .all(|file| file.standing == Standing::New)
        && pending.work.iter().all(|work| work.to_destination)
}

// Every folder that holds a file of the other half must hold this picture's, and the destination
// must hold one.
fn proven_partner(roots: &[PathBuf], place: &ShotPlace, lone: &LoneHalf) -> Option<PathBuf> {
    let mut partner = None;
    for (position, root) in roots.iter().enumerate() {
        let directory = root.join(&place.folder);
        for path in files_of_half(&directory, &place.stem, lone.half.other()) {
            if !is_of_the_same_shot(&path, &lone.identity) {
                return None;
            }
            if position == DESTINATION {
                partner = Some(path);
            }
        }
    }
    partner
}

fn is_of_the_same_shot(path: &Path, identity: &ShotIdentity) -> bool {
    read_header_facts(kind_of(path), path)
        .info
        .and_then(|info| ShotIdentity::of(&identity.card_stem, &info))
        .is_some_and(|found| found.is_same_shot(identity))
}

fn files_of_half(directory: &Path, stem: &str, half: Half) -> Vec<PathBuf> {
    let has_the_stem_and_half = |name: &String| {
        let path = Path::new(name);
        path.file_stem()
            .is_some_and(|found| found.to_string_lossy().eq_ignore_ascii_case(stem))
            && Half::of(kind_of(path)) == Some(half)
    };
    // The names as they are spelled, so that each path can be opened on any file system.
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(has_the_stem_and_half)
        .map(|name| directory.join(name))
        .collect()
}

// A file of its own half may already stand there only when an interrupted run wrote it: it holds
// the same content, and the ledger records no file of that half under the name.
pub(crate) fn leaves_room(
    context: &CopyContext,
    pending: &PendingShot,
    lone: &LoneHalf,
    partner: &PartnerPlace,
    targets: &[Target],
) -> Result<bool, IngestError> {
    let ShotPlace { folder, stem } = &partner.place;
    let extension = pending.shot.primary.extension();
    let mut is_written_already = false;
    for root in &context.settings.roots {
        let directory = root.join(folder);
        let own_name = file_path(&directory, stem, &extension);
        let found = files_of_half(&directory, stem, lone.half);
        if found.iter().any(|path| *path != own_name) {
            return Ok(false);
        }
        is_written_already |= !found.is_empty();
    }
    if is_written_already && !is_left_by_an_interrupted_run(context, lone, partner)? {
        return Ok(false);
    }
    let state = inspect_stem(targets, folder, stem, true, None)?;
    Ok(state != StemState::Occupied)
}

fn is_left_by_an_interrupted_run(
    context: &CopyContext,
    lone: &LoneHalf,
    partner: &PartnerPlace,
) -> Result<bool, IngestError> {
    let recorded = context.ledger.files_recorded_at(&partner.stem_key)?;
    let has_own_half = recorded
        .iter()
        .any(|file| Half::of(kind_of(file.relative_path())) == Some(lone.half));
    Ok(context.settings.filters.skip_ingested && !has_own_half)
}

pub(crate) fn joined_record(
    record: ImageRecord,
    lone: &LoneHalf,
    partner: &PartnerPlace,
) -> ImageRecord {
    let voice_memo = record
        .voice_memo
        .clone()
        .or_else(|| voice_memo_beside(&partner.partner));
    let record = ImageRecord {
        voice_memo,
        ..record
    };
    match lone.half {
        Half::Raw => ImageRecord {
            companion: Some(partner.partner.clone()),
            ..record
        },
        Half::Developed => ImageRecord {
            companion: Some(record.path.clone()),
            path: partner.partner.clone(),
            file_size: partner
                .partner
                .metadata()
                .map_or(record.file_size, |metadata| metadata.len()),
            ..record
        },
    }
}

fn voice_memo_beside(picture: &Path) -> Option<PathBuf> {
    VOICE_MEMO_EXTENSIONS
        .iter()
        .flat_map(|extension| [extension.to_string(), extension.to_ascii_uppercase()])
        .map(|extension| picture.with_extension(extension))
        .find(|memo| memo.is_file())
}
