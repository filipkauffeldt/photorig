use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use photorig_core::{
    CLIP_PICTURE_EXTENSION, LARGEST_CLIP_PICTURE, another_clip_has_the_name, clip_picture,
    clip_picture_beside,
};
use xxhash_rust::xxh3::xxh3_64;

use crate::IngestError;
use crate::claim::{StemState, stem_key};
use crate::copy::{CopyContext, PendingShot};
use crate::destination::{
    Content, OutputFile, Target, file_path, inspect_file_name, publish_missing_files,
};
use crate::ledger::FileKey;
use crate::listing::FileKind;
use crate::presence::DESTINATION;

// A clip matters and its picture does not, so nothing here fails one: it is only logged.
pub(crate) fn read_clip_picture(clip_on_card: &Path) -> Option<OutputFile<'static>> {
    let source = clip_picture(clip_on_card)?;
    read_within_limit(&source)
        .inspect_err(|failure| eprintln!("clip picture {}: {failure}", source.display()))
        .ok()
}

fn read_within_limit(source: &Path) -> io::Result<OutputFile<'static>> {
    let file = File::open(source)?;
    let modified = file
        .metadata()?
        .modified()
        .unwrap_or_else(|_| SystemTime::now());
    let mut bytes = Vec::new();
    file.take(LARGEST_CLIP_PICTURE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > LARGEST_CLIP_PICTURE {
        return Err(io::Error::other("empty or too large"));
    }
    Ok(OutputFile {
        extension: CLIP_PICTURE_EXTENSION.to_owned(),
        hash: xxh3_64(&bytes),
        bytes: Cow::Owned(bytes),
        modified,
        is_generated: false,
        yields_to_existing: true,
    })
}

// A clip must not take a name under which it would be shown with another clip's picture.
pub(crate) fn leaves_the_picture_name_free(
    context: &CopyContext,
    own_files: &[FileKey],
    roots: &[PathBuf],
    folder: &Path,
    stem: &str,
    clip_extension: &str,
    picture: Option<&OutputFile>,
) -> Result<bool, IngestError> {
    let picture_name = format!("{stem}.{CLIP_PICTURE_EXTENSION}");
    let key = stem_key(&context.settings.roots[DESTINATION], folder, &picture_name);
    // Another card may be about to write a clip of this stem and another extension.
    let is_free_of_other_claims = match picture {
        Some(_) => context.reserved_stems.try_reserve(&key, own_files),
        None => !context
            .reserved_stems
            .is_reserved_by_others(&key, own_files),
    };
    if !is_free_of_other_claims {
        return Ok(false);
    }
    let content = picture.map(|picture| Content {
        length: picture.bytes.len() as u64,
        hash: picture.hash,
    });
    for root in roots {
        let directory = root.join(folder);
        let clip = file_path(&directory, stem, clip_extension);
        if content.is_some() && another_clip_has_the_name(&clip) {
            return Ok(false);
        }
        let Some(standing) = clip_picture_beside(&clip) else {
            continue;
        };
        let Some(content) = content else {
            return Ok(false);
        };
        let extension = standing.extension().unwrap_or_default().to_string_lossy();
        let found = inspect_file_name(
            std::slice::from_ref(root),
            folder,
            stem,
            &extension,
            content,
        )?;
        if found != StemState::HoldsSameContent {
            return Ok(false);
        }
    }
    Ok(true)
}

// A clip copied before its picture was taken along stands without one, and gets it when its card
// is ingested again.
pub(crate) fn add_missing_clip_pictures(context: &CopyContext, pending: &PendingShot) {
    if pending.shot.primary.kind != FileKind::Video {
        return;
    }
    let Some(checked) = pending.check.files.first() else {
        return;
    };
    let standing = [&checked.path_in_destination, &checked.path_in_backup];
    let mut picture = None;
    for (position, (root, kept)) in context.settings.roots.iter().zip(standing).enumerate() {
        let is_being_written = pending.work[0].writes_to(position);
        let Some(kept) = kept.as_ref().filter(|_| !is_being_written) else {
            continue;
        };
        let clip = root.join(kept);
        if clip_picture_beside(&clip).is_some() || another_clip_has_the_name(&clip) {
            continue;
        }
        let (Some(folder), Some(stem)) = (kept.parent(), kept.file_stem()) else {
            continue;
        };
        let source = &pending.shot.primary.path;
        if let Some(picture) = picture.get_or_insert_with(|| read_clip_picture(source)) {
            write_clip_picture(context, picture, root, folder, &stem.to_string_lossy());
        }
    }
}

// Each root is written by itself, so that a failing backup leaves the destination its picture.
pub(crate) fn write_clip_picture(
    context: &CopyContext,
    picture: &OutputFile,
    root: &Path,
    folder: &Path,
    stem: &str,
) {
    let target = Target {
        root,
        outputs: vec![picture],
    };
    let published = publish_missing_files(&[target], folder, stem, context.settings.verification);
    if let Err(failure) = published {
        eprintln!("clip picture: {failure}");
    }
}
