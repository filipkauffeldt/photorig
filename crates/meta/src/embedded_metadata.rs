//! The metadata of a DNG, TIFF, PNG, PSD or PSB: read from inside it with its sidecar standing over
//! that, and written into it, after which the sidecar gives up what was written.

use std::fs::{self, File};
use std::io::{self, Cursor, Read, Seek};
use std::path::Path;

use photorig_core::{Orientation, Rating};
use photorig_preview::RawInfo;

use crate::atomic_replace::{replace_file_with_bytes, sync_the_folder_of};
use crate::capture_time::{StoredCaptureDates, states_a_capture_date};
use crate::change::{MetadataChange, MetadataPart};
use crate::crop::{Crop, CropStatement, is_already_in_the_pixels};
use crate::dng_crop::{
    DngCropRefusal, check_that_the_preview_takes_a_crop, state_that_the_preview_is_whole,
};
use crate::error::{MetaError, Result};
use crate::fields::{self, FieldName, FieldValue};
use crate::iim::decode_iim;
use crate::paths::{another_raw_shares_the_sidecar, is_dng_path, sidecar_path_for};
use crate::photo::{
    change_xmp_file_metadata, changed_iim_block, fill_fields_missing_in_xmp, merge_change,
    read_xmp_file_document, reject_a_new_unparseable_date,
};
use crate::photomechanic::PHOTORIG_NAMESPACE;
use crate::png::{blocks_of_a_png, plan_png_rewrite, rewrite_png_file, rewritten_png};
use crate::psd::{blocks_of_a_psd, plan_psd_rewrite, rewrite_psd_file, rewritten_psd};
use crate::psir::{block_with_copies, resource_spans};
use crate::tiff::{
    ARTIST_TAG, COPYRIGHT_TAG, DESCRIPTION_TAG, FileKind, HeldBlocks, INLINE_VALUE_BYTES,
    PHOTOSHOP_TAG, Repeats, blocks_of,
};
use crate::tiff_rewrite::{
    NewBlocks, Storage, open_for_rewriting, plan_rewrite, rewrite_tiff_file, rewritten_tiff,
};
use crate::xml::XmlElement;
use crate::xmp::{
    PhotoMetadata, PropertySpec, RATING_PROPERTY, described_text, has_property, new_document,
    overlay_sidecar, parse_xmp, read_metadata, remove_part, remove_property, replace_property,
    serialize_packet, set_described_text, simple, state_as_empty, states_part,
};

// why: a write cut short can leave half a packet in a PSD, and only one we were writing over is
// ours to write again; the sidecar that stands in meanwhile states it
const WRITING_OVER_PROPERTY: PropertySpec = simple(PHOTORIG_NAMESPACE, "photorig", "WritingOver");

// TIFF 6.0 "Orientation": 1 is the picture as stored, which is also what no tag means.
const UPRIGHT: u16 = 1;

const TAGS_SAYING_A_FIELD_AGAIN: [(u16, FieldName); 3] = [
    (DESCRIPTION_TAG, FieldName::Description),
    (ARTIST_TAG, FieldName::Creator),
    (COPYRIGHT_TAG, FieldName::CopyrightNotice),
];

// ImageJ, OME-TIFF and tifffile keep what a picture's pages mean in ImageDescription.
const PROGRAM_RECORD_STARTS: [&[u8]; 4] = [b"ImageJ=", b"<?xml", b"<OME", b"{\"shape\""];

/// Whether a file of this name takes its metadata inside, as a DNG, TIFF, PNG, PSD or PSB does.
pub fn is_written_into(path: &Path) -> bool {
    FileKind::of(path).is_some()
}

/// What a copy of a card's file that takes its metadata inside and of its sidecar should hold;
/// `None` keeps the card's bytes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CopyWithMetadata {
    pub file: Option<Vec<u8>>,
    pub card_sidecar: Option<Vec<u8>>,
}

#[derive(Default)]
pub(crate) struct EmbeddedEdit<'a> {
    change: MetadataChange,
    capture_dates: Option<&'a StoredCaptureDates>,
}

impl EmbeddedEdit<'_> {
    pub(crate) fn of(change: MetadataChange) -> Self {
        Self {
            change,
            capture_dates: None,
        }
    }

    fn is_empty(&self) -> bool {
        self.change.is_empty() && self.capture_dates.is_none()
    }
}

/// Puts the metadata `desired` makes of what a file shows into a copy of it held in memory; `name`
/// says what kind of file it is. One but a DNG that cannot be rewritten gets it all in the
/// sidecar.
pub fn copy_with_metadata_inside(
    name: &Path,
    bytes: &[u8],
    card_sidecar: Option<&[u8]>,
    desired: impl FnOnce(PhotoMetadata) -> PhotoMetadata,
) -> Result<CopyWithMetadata> {
    let Some(kind) = FileKind::of(name) else {
        return Ok(CopyWithMetadata::default());
    };
    let sidecar = parsed_card_sidecar(card_sidecar)?;
    let blocks = blocks_held_in(&mut Cursor::new(bytes), kind)?;
    let edit = edit_of_the_copy(&blocks, kind, sidecar.as_ref(), desired);
    if edit.is_empty() {
        return Ok(CopyWithMetadata::default());
    }
    let beside = sidecar.clone().unwrap_or_else(new_document);
    let rewritten = match kind {
        FileKind::Photoshop => rewritten_psd(bytes, |file, existing| {
            composed_blocks(file, existing, kind, &beside, &edit)
        }),
        FileKind::Dng | FileKind::Tiff => rewritten_tiff(bytes, |file, existing| {
            composed_blocks(file, existing, kind, &beside, &edit)
        }),
        FileKind::Png => rewritten_png(bytes, |file, existing| {
            composed_blocks(file, existing, kind, &beside, &edit)
        }),
    };
    let file = match rewritten {
        Ok(file) => file,
        Err(refusal) if kind != FileKind::Dng && refusal.leaves_the_file_unwritable() => {
            eprintln!("{}: {refusal}; kept in its sidecar instead", name.display());
            return Ok(CopyWithMetadata {
                file: None,
                card_sidecar: Some(card_sidecar_stating(beside, &edit)),
            });
        }
        Err(failure) => return Err(failure),
    };
    let card_sidecar = sidecar.and_then(|held| {
        let mut document = held.clone();
        drop_what_the_file_now_holds(&mut document, &edit);
        (document != held).then(|| serialize_packet(&document).into_bytes())
    });
    Ok(CopyWithMetadata { file, card_sidecar })
}

/// What the sidecar of a file too large to rewrite in memory should say, read against the copy of
/// it at `path`; `None` where `desired` changes nothing.
pub fn sidecar_beside_large_file(
    path: &Path,
    card_sidecar: Option<&[u8]>,
    desired: impl FnOnce(PhotoMetadata) -> PhotoMetadata,
) -> Result<Option<Vec<u8>>> {
    let Some(kind) = FileKind::of(path) else {
        return Ok(None);
    };
    let sidecar = parsed_card_sidecar(card_sidecar)?;
    let blocks = read_held_blocks(path)?;
    let edit = edit_of_the_copy(&blocks, kind, sidecar.as_ref(), desired);
    let beside = sidecar.unwrap_or_else(new_document);
    Ok((!edit.is_empty()).then(|| card_sidecar_stating(beside, &edit)))
}

fn parsed_card_sidecar(card_sidecar: Option<&[u8]>) -> Result<Option<XmlElement>> {
    card_sidecar
        .map(|packet| parse_xmp(&String::from_utf8_lossy(packet)))
        .transpose()
}

fn edit_of_the_copy(
    blocks: &HeldBlocks,
    kind: FileKind,
    sidecar: Option<&XmlElement>,
    desired: impl FnOnce(PhotoMetadata) -> PhotoMetadata,
) -> EmbeddedEdit<'static> {
    let mut shown = metadata_inside(blocks, kind);
    if let Some(sidecar) = sidecar {
        overlay_sidecar(&mut shown, sidecar);
    }
    let change = MetadataChange::between(&shown.clone(), &desired(shown));
    EmbeddedEdit::of(change.without(MetadataPart::Crop))
}

fn card_sidecar_stating(mut document: XmlElement, edit: &EmbeddedEdit) -> Vec<u8> {
    state_beside_the_file(&mut document, edit);
    serialize_packet(&document).into_bytes()
}

/// Whether a copy of this file can carry metadata inside it.
pub fn takes_metadata_inside(path: &Path) -> bool {
    let (Some(kind), Ok(mut file)) = (FileKind::of(path), File::open(path)) else {
        return false;
    };
    let planned = match kind {
        FileKind::Photoshop => {
            plan_psd_rewrite(&mut file, |_, existing| reading_every_block(existing)).map(drop)
        }
        FileKind::Dng | FileKind::Tiff => {
            plan_rewrite(&mut file, |_, existing| reading_every_block(existing)).map(drop)
        }
        FileKind::Png => {
            plan_png_rewrite(&mut file, |_, existing| reading_every_block(existing)).map(drop)
        }
    };
    planned.is_ok()
}

// Changes nothing, and fails on what a save would have to refuse.
fn reading_every_block(existing: &HeldBlocks) -> Result<NewBlocks> {
    existing.whole_xmp_document()?;
    if let Some(resources) = photoshop_resources(existing)? {
        resource_spans(resources)?;
    }
    if let Some(block) = existing
        .iim(FileKind::Tiff)
        .filter(|block| !is_blank(block))
    {
        decode_iim(block)?;
    }
    Ok(NewBlocks::default())
}

/// Writes `metadata` into a file that takes it inside, or fails: nothing goes beside it, as it
/// would when `write_photo_metadata` meets a file it cannot rewrite.
pub fn write_metadata_inside(path: &Path, metadata: &PhotoMetadata) -> Result<()> {
    let Some(kind) = FileKind::of(path) else {
        return Err(MetaError::TiffDirectoryDamaged);
    };
    let sidecar = sidecar_path_for(path);
    let change = MetadataChange::between(&read_embedded_metadata(path, &sidecar, kind)?, metadata);
    let edit = EmbeddedEdit::of(change.without(MetadataPart::Crop));
    save_into_file(path, &sidecar, kind, &edit)
}

// Room a writer left for an IPTC block it never filled.
fn is_blank(iim_block: &[u8]) -> bool {
    iim_block.iter().all(|&byte| byte == 0)
}

fn photoshop_resources(existing: &HeldBlocks) -> Result<Option<&[u8]>> {
    let unreadable = MetaError::BlockUnreadable {
        block: "Photoshop resources",
    };
    existing
        .repeats
        .get(&PHOTOSHOP_TAG)
        .map(|resources| resources.as_deref().ok_or(unreadable))
        .transpose()
}

/// Whether the XMP inside a DNG rates it, if only to say it has no rating.
pub fn dng_states_a_rating(path: &Path) -> bool {
    read_held_blocks(path)
        .ok()
        .and_then(|blocks| blocks.xmp_document())
        .is_some_and(|document| has_property(&document, RATING_PROPERTY))
}

pub(crate) fn read_embedded_metadata(
    path: &Path,
    sidecar: &Path,
    kind: FileKind,
) -> Result<PhotoMetadata> {
    let mut stated = StatedOfAFile::read(path, sidecar, kind)?;
    if kind == FileKind::Dng
        && stated.metadata.crop.stated_crop().is_some()
        && stated.crop_refusal(path).is_some()
    {
        stated.metadata.crop = CropStatement::NoCrop;
    }
    Ok(stated.metadata)
}

/// Why no crop can be drawn on this DNG, where one cannot; `None` for every other file.
pub fn dng_crop_refusal(dng: &Path) -> Option<DngCropRefusal> {
    if !is_dng_path(dng) {
        return None;
    }
    StatedOfAFile::read(dng, &sidecar_path_for(dng), FileKind::Dng)
        .ok()?
        .crop_refusal(dng)
}

/// The crop a DNG states but its own preview cannot show, for another picture of the shot.
pub fn crop_kept_off_the_dng_preview(dng: &Path) -> Option<Crop> {
    if !is_dng_path(dng) {
        return None;
    }
    let stated = StatedOfAFile::read(dng, &sidecar_path_for(dng), FileKind::Dng).ok()?;
    stated
        .metadata
        .crop
        .stated_crop()
        .filter(|_| stated.crop_refusal(dng).is_some())
}

struct StatedOfAFile {
    metadata: PhotoMetadata,
    blocks: HeldBlocks,
    beside: XmlElement,
}

impl StatedOfAFile {
    fn read(path: &Path, sidecar: &Path, kind: FileKind) -> Result<Self> {
        // why: a save writes the file and then the sidecar, so reading the other way round loses
        // nothing
        let beside = read_xmp_file_document(sidecar)?;
        let blocks = read_held_blocks(path)?;
        let mut metadata = metadata_inside(&blocks, kind);
        overlay_sidecar(&mut metadata, &beside);
        Ok(Self {
            metadata,
            blocks,
            beside,
        })
    }

    fn crop_refusal(&self, dng: &Path) -> Option<DngCropRefusal> {
        let Ok(mut file) = File::open(dng) else {
            return Some(DngCropRefusal::NoWholePreview);
        };
        let crop = self.metadata.crop.stated_crop();
        check_the_crop(&mut file, &self.blocks, &self.beside, crop).err()
    }
}

fn check_the_crop(
    dng: &mut (impl Read + Seek),
    blocks: &HeldBlocks,
    beside: &XmlElement,
    stated: Option<Crop>,
) -> std::result::Result<(), DngCropRefusal> {
    let inside = blocks.xmp_document();
    if inside.iter().chain([beside]).any(is_already_in_the_pixels) {
        return Err(DngCropRefusal::CropAlreadyApplied);
    }
    let raw = RawInfo::from_reader(dng).map_err(|_| DngCropRefusal::NoWholePreview)?;
    check_that_the_preview_takes_a_crop(&raw, blocks, stated)
}

pub(crate) fn change_embedded_metadata(
    path: &Path,
    sidecar: &Path,
    kind: FileKind,
    change: &MetadataChange,
) -> Result<()> {
    match kind {
        FileKind::Dng => change_dng_metadata(path, sidecar, change),
        FileKind::Tiff | FileKind::Photoshop | FileKind::Png => {
            change_picture_metadata(path, sidecar, change)
        }
    }
}

fn change_dng_metadata(dng: &Path, sidecar: &Path, change: &MetadataChange) -> Result<()> {
    let save = |change| save_into_file(dng, sidecar, FileKind::Dng, &EmbeddedEdit::of(change));
    match save(change.clone()) {
        // why: the save queue puts a failed change in front of every later one of the file, so
        // what came with the refused crop has to be saved without it
        Err(MetaError::DngCropRefused(refusal)) => {
            save(change.clone().without(MetadataPart::Crop))?;
            Err(refusal.into())
        }
        saved => saved,
    }
}

fn change_picture_metadata(path: &Path, sidecar: &Path, change: &MetadataChange) -> Result<()> {
    // why: no preview of a picture's own takes a crop, so one stays a statement beside the file
    let crop = change.only(|part| part == MetadataPart::Crop);
    if !crop.is_empty() {
        change_xmp_file_metadata(sidecar, &crop)?;
    }
    let edit = EmbeddedEdit::of(change.clone().without(MetadataPart::Crop));
    save_or_keep_beside(path, sidecar, &edit)
}

fn save_or_keep_beside(path: &Path, sidecar: &Path, edit: &EmbeddedEdit) -> Result<()> {
    let Some(kind) = FileKind::of(path) else {
        return Ok(());
    };
    match save_into_file(path, sidecar, kind, edit) {
        Err(refusal) if refusal.leaves_the_file_unwritable() => {
            eprintln!("{}: {refusal}; kept in its sidecar instead", path.display());
            let mut document = read_xmp_file_document(sidecar)?;
            state_beside_the_file(&mut document, edit);
            replace_file_with_bytes(sidecar, serialize_packet(&document).as_bytes())
        }
        saved => saved,
    }
}

// What the file still says would show through a value that was only left out, so a removed one is
// stated as empty.
fn state_beside_the_file(sidecar: &mut XmlElement, edit: &EmbeddedEdit) {
    merge_change(sidecar, &edit.change);
    for part in edit.change.parts() {
        if !states_part(sidecar, part) {
            state_as_empty(sidecar, part);
        }
    }
    if let Some(dates) = edit.capture_dates {
        dates.write_to(sidecar);
    }
}

pub(crate) fn write_embedded_metadata(
    path: &Path,
    sidecar: &Path,
    kind: FileKind,
    metadata: &PhotoMetadata,
) -> Result<()> {
    let change = MetadataChange::between(&read_embedded_metadata(path, sidecar, kind)?, metadata)
        .without(MetadataPart::Crop);
    match kind {
        FileKind::Dng => save_into_file(path, sidecar, kind, &EmbeddedEdit::of(change)),
        FileKind::Tiff | FileKind::Photoshop | FileKind::Png => {
            change_picture_metadata(path, sidecar, &change)
        }
    }
}

/// The dates the file itself states, which an undone capture time shift puts back.
pub(crate) fn embedded_capture_dates(path: &Path, kind: FileKind) -> Result<StoredCaptureDates> {
    let blocks = read_held_blocks(path)?;
    let mut dates = blocks
        .xmp_document()
        .map(|document| StoredCaptureDates::read_from(&document))
        .unwrap_or_default();
    dates.photoshop_date_created = dates
        .photoshop_date_created
        .or_else(|| metadata_inside(&blocks, kind).fields.date_created);
    Ok(dates)
}

pub(crate) fn write_embedded_capture_dates(
    path: &Path,
    sidecar: &Path,
    kind: FileKind,
    dates: &StoredCaptureDates,
) -> Result<()> {
    let shown = read_embedded_metadata(path, sidecar, kind)?;
    let mut dated = shown.clone();
    dated.fields.date_created = dates.photoshop_date_created.clone();
    let edit = EmbeddedEdit {
        capture_dates: Some(dates),
        ..EmbeddedEdit::of(MetadataChange::between(&shown, &dated))
    };
    match kind {
        FileKind::Dng => save_into_file(path, sidecar, kind, &edit),
        FileKind::Tiff | FileKind::Photoshop | FileKind::Png => {
            save_or_keep_beside(path, sidecar, &edit)
        }
    }
}

/// What the file at `path` holds inside; nothing for one that is not there or takes none.
pub(crate) fn read_held_blocks(path: &Path) -> Result<HeldBlocks> {
    let Some(kind) = FileKind::of(path) else {
        return Ok(HeldBlocks::default());
    };
    match File::open(path) {
        Ok(mut file) => blocks_held_in(&mut file, kind),
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => Ok(HeldBlocks::default()),
        Err(failure) => Err(failure.into()),
    }
}

fn blocks_held_in(file: &mut (impl Read + Seek), kind: FileKind) -> Result<HeldBlocks> {
    match kind {
        FileKind::Photoshop => blocks_of_a_psd(file),
        FileKind::Dng | FileKind::Tiff => blocks_of(file),
        FileKind::Png => blocks_of_a_png(file),
    }
}

fn metadata_inside(blocks: &HeldBlocks, kind: FileKind) -> PhotoMetadata {
    let mut metadata = blocks
        .xmp_document()
        .map(|document| read_metadata(&document))
        .unwrap_or_default();
    if let Some(iim_fields) = blocks.iim_fields(kind) {
        fill_fields_missing_in_xmp(&mut metadata.fields, &iim_fields);
    }
    // why: as in Adobe's DNG SDK, the first directory stands over the XMP inside the file
    let stated_by_the_first_directory = blocks.orientation.map(Orientation::from_exif);
    metadata.orientation = stated_by_the_first_directory.or(metadata.orientation);
    if kind != FileKind::Dng {
        metadata.crop = CropStatement::Unstated;
    }
    metadata
}

fn save_into_file(path: &Path, sidecar: &Path, kind: FileKind, edit: &EmbeddedEdit) -> Result<()> {
    save_into_file_overwriting_through(path, sidecar, kind, edit, open_for_rewriting)
}

// The sidecar is read first, so that a damaged one stops the save before the file changes, and
// written last, so that it keeps winning until the file holds the values. A PSD written over gets
// one in between too.
pub(crate) fn save_into_file_overwriting_through<Writable: Storage>(
    path: &Path,
    sidecar: &Path,
    kind: FileKind,
    edit: &EmbeddedEdit,
    open_for_overwriting: impl FnOnce(&Path) -> Result<Writable>,
) -> Result<()> {
    if edit.is_empty() {
        return Ok(());
    }
    let sidecar_after = sidecar_after_the_save(path, sidecar, kind, edit)?;
    let beside = read_xmp_file_document(sidecar)?;
    let held_text = sidecar.exists().then(|| fs::read(sidecar)).transpose()?;
    let compose = |file: &mut File, existing: &HeldBlocks| {
        composed_blocks(file, existing, kind, &beside, edit)
    };
    let mut is_stood_in = false;
    let saved = match kind {
        FileKind::Photoshop => {
            rewrite_psd_file(path, compose, open_for_overwriting, |overwritten| {
                is_stood_in = true;
                let held = held_text.is_some().then_some(&beside);
                let standing = sidecar_standing_in(held, overwritten, kind, edit);
                write_to_stay(sidecar, serialize_packet(&standing).as_bytes())
            })
        }
        FileKind::Dng | FileKind::Tiff => rewrite_tiff_file(path, compose),
        FileKind::Png => rewrite_png_file(path, compose),
    };
    // why: nothing was written over, so another program's save must not be covered by ours
    if is_stood_in && matches!(saved, Err(MetaError::FileChanged)) {
        put_the_sidecar_back(sidecar, held_text.as_deref())?;
    }
    saved?;
    match sidecar_after {
        Some(document) => replace_file_with_bytes(sidecar, serialize_packet(&document).as_bytes()),
        None if is_stood_in => put_the_sidecar_back(sidecar, held_text.as_deref()),
        None => Ok(()),
    }
}

// Everything the file is about to show, so that a packet cut short half way loses none of it.
fn sidecar_standing_in(
    held: Option<&XmlElement>,
    overwritten: &HeldBlocks,
    kind: FileKind,
    edit: &EmbeddedEdit,
) -> XmlElement {
    let mut sidecar = held
        .cloned()
        .or_else(|| overwritten.xmp_document())
        .unwrap_or_else(new_document);
    let inside = metadata_inside(overwritten, kind);
    let only_in_the_file = MetadataChange::between(&PhotoMetadata::default(), &inside)
        .only(|part| !held.is_some_and(|held| states_part(held, part)));
    merge_change(&mut sidecar, &only_in_the_file);
    state_beside_the_file(&mut sidecar, edit);
    set_described_text(&mut sidecar, WRITING_OVER_PROPERTY, "True");
    sidecar
}

// The document a save edits, and the file's own to tell whether it changed: none where our write
// over it was cut short, which the sidecar then replaces whole.
fn document_to_edit(
    existing: &HeldBlocks,
    kind: FileKind,
    beside: &XmlElement,
) -> Result<(XmlElement, Option<XmlElement>)> {
    let was_being_written_over =
        kind == FileKind::Photoshop && described_text(beside, WRITING_OVER_PROPERTY).is_some();
    match existing.whole_xmp_document() {
        Ok(packet) => {
            let held = packet.unwrap_or_else(new_document);
            Ok((held.clone(), Some(held)))
        }
        Err(_) if was_being_written_over => {
            let mut standing = beside.clone();
            remove_property(&mut standing, WRITING_OVER_PROPERTY);
            Ok((standing, None))
        }
        Err(failure) => Err(failure),
    }
}

fn write_to_stay(path: &Path, bytes: &[u8]) -> Result<()> {
    replace_file_with_bytes(path, bytes)?;
    sync_the_folder_of(path);
    Ok(())
}

fn put_the_sidecar_back(sidecar: &Path, held_text: Option<&[u8]>) -> Result<()> {
    match held_text {
        Some(text) => replace_file_with_bytes(sidecar, text),
        None => Ok(fs::remove_file(sidecar)?),
    }
}

fn sidecar_after_the_save(
    path: &Path,
    sidecar: &Path,
    kind: FileKind,
    edit: &EmbeddedEdit,
) -> Result<Option<XmlElement>> {
    if !sidecar.exists() {
        return Ok(None);
    }
    let held = parse_xmp(&fs::read_to_string(sidecar)?)?;
    let mut document = held.clone();
    match kind == FileKind::Dng && another_raw_shares_the_sidecar(path) {
        // why: the other raw reads only the sidecar, so what it states is kept current instead
        true => update_what_the_sidecar_states(&mut document, edit),
        false => drop_what_the_file_now_holds(&mut document, edit),
    }
    remove_property(&mut document, WRITING_OVER_PROPERTY);
    Ok((document != held).then_some(document))
}

fn drop_what_the_file_now_holds(sidecar: &mut XmlElement, edit: &EmbeddedEdit) {
    for part in edit.change.parts() {
        remove_part(sidecar, part);
    }
    if edit.capture_dates.is_some() {
        StoredCaptureDates::default().write_to(sidecar);
    }
}

fn update_what_the_sidecar_states(sidecar: &mut XmlElement, edit: &EmbeddedEdit) {
    let stated = edit.change.only(|part| states_part(sidecar, part));
    let dates = edit
        .capture_dates
        .filter(|_| states_a_capture_date(sidecar));
    merge_change(sidecar, &stated);
    if let Some(dates) = dates {
        dates.write_to(sidecar);
    }
}

fn composed_blocks(
    file: &mut (impl Read + Seek),
    existing: &HeldBlocks,
    kind: FileKind,
    beside: &XmlElement,
    edit: &EmbeddedEdit,
) -> Result<NewBlocks> {
    let (document, held) = document_to_edit(existing, kind, beside)?;
    let before = metadata_inside(existing, kind);
    let mut after = before.clone();
    edit.change.apply_to(&mut after);
    reject_a_new_unparseable_date(&after.fields, before.fields.date_created.as_deref())?;
    let mut document = edited_document(document, edit);
    if edit.change.changes(MetadataPart::Crop) && after.crop.stated_crop().is_some() {
        let mut shown = before.clone();
        overlay_sidecar(&mut shown, beside);
        check_the_crop(file, existing, beside, shown.crop.stated_crop())?;
        state_that_the_preview_is_whole(&mut document, existing);
    }
    let fields_change = edit.change.changes_fields() && after.fields != before.fields;
    let iim_block = match held_iim(existing, kind).filter(|_| fields_change) {
        Some(block) => {
            let block = if is_blank(block) { &[] } else { block };
            let xmp = read_metadata(&document);
            Some(changed_iim_block(&edit.change, &xmp, block.to_vec())?)
        }
        None => None,
    };
    let xmp_packet = (held.as_ref() != Some(&document))
        .then(|| packet_that_reads_back(&document))
        .transpose()?;
    let repeats = match kind {
        FileKind::Dng => Repeats::new(),
        FileKind::Tiff | FileKind::Photoshop | FileKind::Png => {
            repeats_in_step(existing, edit, &after, &xmp_packet, &iim_block)?
        }
    };
    Ok(NewBlocks {
        orientation: orientation_to_state(existing, kind, edit, &after),
        xmp_packet,
        iim_block,
        repeats,
    })
}

// A DNG gets no IPTC it did not have, and a PNG none at all; a TIFF or PSD does, as a JPEG does.
fn held_iim(existing: &HeldBlocks, kind: FileKind) -> Option<&[u8]> {
    match kind {
        FileKind::Dng => existing.iim(kind),
        FileKind::Tiff | FileKind::Photoshop => Some(existing.iim(kind).unwrap_or_default()),
        FileKind::Png => None,
    }
}

// A DNG's orientation is set only where its camera stated one.
fn orientation_to_state(
    existing: &HeldBlocks,
    kind: FileKind,
    edit: &EmbeddedEdit,
    after: &PhotoMetadata,
) -> Option<u16> {
    if !edit.change.changes(MetadataPart::Orientation) {
        return None;
    }
    let stated = after.orientation.map(|turned| turned as u16);
    match kind {
        FileKind::Dng => {
            stated.filter(|&turned| existing.orientation.is_some_and(|held| held != turned))
        }
        // why: undoing the turn of a picture that had none states no orientation, which is upright
        FileKind::Tiff | FileKind::Photoshop | FileKind::Png => {
            Some(stated.unwrap_or(UPRIGHT)).filter(|&turned| existing.orientation != Some(turned))
        }
    }
}

// Other readers, and Adobe's where the XMP and IPTC have nothing left to say, go by these tags and
// by Photoshop's own copies, so they follow the edit. None is added.
fn repeats_in_step(
    existing: &HeldBlocks,
    edit: &EmbeddedEdit,
    after: &PhotoMetadata,
    xmp_packet: &Option<Vec<u8>>,
    iim_block: &Option<Vec<u8>>,
) -> Result<Repeats> {
    let mut repeats = text_tags_in_step(existing, edit, after);
    if let Some(resources) = photoshop_resources(existing)? {
        let changed = block_with_copies(resources, xmp_packet.as_deref(), iim_block.as_deref())?;
        if let Some(changed) = changed {
            let is_worth_keeping = changed.len() as u64 > INLINE_VALUE_BYTES;
            repeats.insert(PHOTOSHOP_TAG, is_worth_keeping.then_some(changed));
        }
    }
    Ok(repeats)
}

fn text_tags_in_step(existing: &HeldBlocks, edit: &EmbeddedEdit, after: &PhotoMetadata) -> Repeats {
    TAGS_SAYING_A_FIELD_AGAIN
        .into_iter()
        .filter(|&(_, field)| edit.change.changes(MetadataPart::Field(field)))
        .filter_map(|(tag, field)| {
            let held = existing.repeats.get(&tag)?;
            let stated = tag_text_of(fields::value(&after.fields, field));
            let is_a_program_record = held.as_deref().is_some_and(is_a_program_record);
            (*held != stated && !is_a_program_record).then_some((tag, stated))
        })
        .collect()
}

fn is_a_program_record(description: &[u8]) -> bool {
    PROGRAM_RECORD_STARTS
        .iter()
        .any(|start| description.starts_with(start))
}

// NUL-terminated as TIFF 6.0 has ASCII; several creators are joined as Adobe joins them.
fn tag_text_of(value: Option<FieldValue>) -> Option<Vec<u8>> {
    let text = match value? {
        FieldValue::Text(text) => text,
        FieldValue::List(items) => items.join("; "),
        FieldValue::Number(number) => number.to_string(),
    };
    (!text.is_empty()).then(|| {
        let mut bytes = text.into_bytes();
        bytes.push(0);
        bytes
    })
}

fn edited_document(mut document: XmlElement, edit: &EmbeddedEdit) -> XmlElement {
    merge_change(&mut document, &edit.change);
    // why: a stated 0 keeps a camera's own rating from showing again after it was cleared
    if edit.change.changes(MetadataPart::Rating) && !has_property(&document, RATING_PROPERTY) {
        let no_stars = Rating::default().stars().to_string();
        replace_property(&mut document, RATING_PROPERTY, Some(vec![no_stars]));
    }
    if let Some(dates) = edit.capture_dates {
        dates.write_to(&mut document);
    }
    document
}

fn packet_that_reads_back(document: &XmlElement) -> Result<Vec<u8>> {
    let packet = serialize_packet(document);
    let read_back = parse_xmp(&packet).map_err(|_| MetaError::WriteUnverified)?;
    match read_metadata(&read_back) == read_metadata(document) {
        true => Ok(packet.into_bytes()),
        false => Err(MetaError::WriteUnverified),
    }
}

#[cfg(test)]
#[path = "tiff_metadata_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tiff_plain_tests.rs"]
mod plain_tests;
