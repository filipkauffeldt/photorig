//! A DNG's metadata: read from inside it with its sidecar standing over that, and written into
//! it, after which the sidecar gives up what was written.

use std::fs::{self, File};
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use photorig_core::{Orientation, Rating};
use photorig_preview::RawInfo;

use crate::atomic_replace::replace_file_with_bytes;
use crate::capture_time::{StoredCaptureDates, states_a_capture_date};
use crate::change::{MetadataChange, MetadataPart};
use crate::crop::{Crop, CropStatement, is_already_in_the_pixels};
use crate::dng_crop::{
    DngCropRefusal, check_that_the_preview_takes_a_crop, state_that_the_preview_is_whole,
};
use crate::error::{MetaError, Result};
use crate::paths::{another_raw_shares_the_sidecar, is_dng_path, sidecar_path_for};
use crate::photo::{
    changed_iim_block, fill_fields_missing_in_xmp, merge_change, read_xmp_file_document,
    reject_a_new_unparseable_date,
};
use crate::tiff::{TiffBlocks, blocks_of, read_dng_blocks};
use crate::tiff_rewrite::{NewBlocks, rewrite_tiff_file, rewritten_tiff};
use crate::xml::XmlElement;
use crate::xmp::{
    PhotoMetadata, RATING_PROPERTY, has_property, new_document, overlay_sidecar, parse_xmp,
    read_metadata, remove_part, replace_property, serialize_packet, states_part,
};

/// What a copy of a card's DNG and of its sidecar should hold; `None` keeps the card's bytes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TiffCopy {
    pub file: Option<Vec<u8>>,
    pub card_sidecar: Option<Vec<u8>>,
}

#[derive(Default)]
struct TiffEdit<'a> {
    change: MetadataChange,
    capture_dates: Option<&'a StoredCaptureDates>,
}

impl TiffEdit<'_> {
    fn of(change: MetadataChange) -> Self {
        Self {
            change,
            capture_dates: None,
        }
    }

    fn is_empty(&self) -> bool {
        self.change.is_empty() && self.capture_dates.is_none()
    }
}

/// Puts the metadata `desired` makes of what the DNG shows into a copy of it held in memory.
pub fn tiff_copy_with_metadata(
    dng: &[u8],
    card_sidecar: Option<&[u8]>,
    desired: impl FnOnce(PhotoMetadata) -> PhotoMetadata,
) -> Result<TiffCopy> {
    let sidecar = card_sidecar
        .map(|packet| parse_xmp(&String::from_utf8_lossy(packet)))
        .transpose()?;
    let mut shown = metadata_inside(&blocks_of(&mut Cursor::new(dng))?);
    if let Some(sidecar) = &sidecar {
        overlay_sidecar(&mut shown, sidecar);
    }
    let change = MetadataChange::between(&shown.clone(), &desired(shown));
    let edit = TiffEdit::of(change.without(MetadataPart::Crop));
    if edit.is_empty() {
        return Ok(TiffCopy::default());
    }
    let beside = sidecar.clone().unwrap_or_else(new_document);
    let file = rewritten_tiff(dng, |file, existing| {
        composed_blocks(file, existing, &beside, &edit)
    })?;
    let card_sidecar = sidecar.and_then(|held| {
        let mut document = held.clone();
        drop_what_the_dng_now_holds(&mut document, &edit);
        (document != held).then(|| serialize_packet(&document).into_bytes())
    });
    Ok(TiffCopy { file, card_sidecar })
}

/// Whether the XMP inside a DNG rates it, if only to say it has no rating.
pub fn dng_states_a_rating(path: &Path) -> bool {
    read_dng_blocks(path)
        .ok()
        .and_then(|blocks| blocks.xmp_document())
        .is_some_and(|document| has_property(&document, RATING_PROPERTY))
}

pub(crate) fn read_dng_metadata(dng: &Path, sidecar: &Path) -> Result<PhotoMetadata> {
    let mut stated = StatedOfADng::read(dng, sidecar)?;
    if stated.metadata.crop.stated_crop().is_some() && stated.crop_refusal(dng).is_some() {
        stated.metadata.crop = CropStatement::NoCrop;
    }
    Ok(stated.metadata)
}

/// Why no crop can be drawn on this DNG, where one cannot; `None` for every other file.
pub fn dng_crop_refusal(dng: &Path) -> Option<DngCropRefusal> {
    if !is_dng_path(dng) {
        return None;
    }
    StatedOfADng::read(dng, &sidecar_path_for(dng))
        .ok()?
        .crop_refusal(dng)
}

/// The crop a DNG states but its own preview cannot show, for another picture of the shot.
pub fn crop_kept_off_the_dng_preview(dng: &Path) -> Option<Crop> {
    if !is_dng_path(dng) {
        return None;
    }
    let stated = StatedOfADng::read(dng, &sidecar_path_for(dng)).ok()?;
    stated
        .metadata
        .crop
        .stated_crop()
        .filter(|_| stated.crop_refusal(dng).is_some())
}

struct StatedOfADng {
    metadata: PhotoMetadata,
    blocks: TiffBlocks,
    beside: XmlElement,
}

impl StatedOfADng {
    fn read(dng: &Path, sidecar: &Path) -> Result<Self> {
        // why: a save writes the DNG and then the sidecar, so reading the other way round loses
        // nothing
        let beside = read_xmp_file_document(sidecar)?;
        let blocks = read_dng_blocks(dng)?;
        let mut metadata = metadata_inside(&blocks);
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
    blocks: &TiffBlocks,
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

pub(crate) fn change_dng_metadata(
    dng: &Path,
    sidecar: &Path,
    change: &MetadataChange,
) -> Result<()> {
    match save_into_dng(dng, sidecar, &TiffEdit::of(change.clone())) {
        // why: the save queue puts a failed change in front of every later one of the file, so
        // what came with the refused crop has to be saved without it
        Err(MetaError::DngCropRefused(refusal)) => {
            let rest = change.clone().without(MetadataPart::Crop);
            save_into_dng(dng, sidecar, &TiffEdit::of(rest))?;
            Err(refusal.into())
        }
        saved => saved,
    }
}

pub(crate) fn write_dng_metadata(
    dng: &Path,
    sidecar: &Path,
    metadata: &PhotoMetadata,
) -> Result<()> {
    let change = MetadataChange::between(&read_dng_metadata(dng, sidecar)?, metadata);
    let edit = TiffEdit::of(change.without(MetadataPart::Crop));
    save_into_dng(dng, sidecar, &edit)
}

/// The dates the DNG itself states, which an undone capture time shift puts back.
pub(crate) fn dng_capture_dates(dng: &Path) -> Result<StoredCaptureDates> {
    let blocks = read_dng_blocks(dng)?;
    let mut dates = blocks
        .xmp_document()
        .map(|document| StoredCaptureDates::read_from(&document))
        .unwrap_or_default();
    dates.photoshop_date_created = dates
        .photoshop_date_created
        .or_else(|| metadata_inside(&blocks).fields.date_created);
    Ok(dates)
}

pub(crate) fn write_dng_capture_dates(
    dng: &Path,
    sidecar: &Path,
    dates: &StoredCaptureDates,
) -> Result<()> {
    let shown = read_dng_metadata(dng, sidecar)?;
    let mut dated = shown.clone();
    dated.fields.date_created = dates.photoshop_date_created.clone();
    let edit = TiffEdit {
        capture_dates: Some(dates),
        ..TiffEdit::of(MetadataChange::between(&shown, &dated))
    };
    save_into_dng(dng, sidecar, &edit)
}

fn metadata_inside(blocks: &TiffBlocks) -> PhotoMetadata {
    let mut metadata = blocks
        .xmp_document()
        .map(|document| read_metadata(&document))
        .unwrap_or_default();
    if let Some(iim_fields) = blocks.iim_fields() {
        fill_fields_missing_in_xmp(&mut metadata.fields, &iim_fields);
    }
    // why: as in Adobe's DNG SDK, the first directory stands over the XMP inside the file
    let stated_by_the_first_directory = blocks.orientation.map(Orientation::from_exif);
    metadata.orientation = stated_by_the_first_directory.or(metadata.orientation);
    metadata
}

// The sidecar is read first, so that a damaged one stops the save before the DNG changes, and
// written last, so that it keeps winning until the DNG holds the values.
fn save_into_dng(dng: &Path, sidecar: &Path, edit: &TiffEdit) -> Result<()> {
    if edit.is_empty() {
        return Ok(());
    }
    let sidecar_after = sidecar_after_the_save(dng, sidecar, edit)?;
    let beside = read_xmp_file_document(sidecar)?;
    rewrite_tiff_file(dng, |file, existing| {
        composed_blocks(file, existing, &beside, edit)
    })?;
    if let Some(document) = sidecar_after {
        replace_file_with_bytes(sidecar, serialize_packet(&document).as_bytes())?;
    }
    Ok(())
}

fn sidecar_after_the_save(
    dng: &Path,
    sidecar: &Path,
    edit: &TiffEdit,
) -> Result<Option<XmlElement>> {
    if !sidecar.exists() {
        return Ok(None);
    }
    let held = parse_xmp(&fs::read_to_string(sidecar)?)?;
    let mut document = held.clone();
    match another_raw_shares_the_sidecar(dng) {
        // why: the other raw reads only the sidecar, so what it states is kept current instead
        true => update_what_the_sidecar_states(&mut document, edit),
        false => drop_what_the_dng_now_holds(&mut document, edit),
    }
    Ok((document != held).then_some(document))
}

fn drop_what_the_dng_now_holds(sidecar: &mut XmlElement, edit: &TiffEdit) {
    for part in edit.change.parts() {
        remove_part(sidecar, part);
    }
    if edit.capture_dates.is_some() {
        StoredCaptureDates::default().write_to(sidecar);
    }
}

fn update_what_the_sidecar_states(sidecar: &mut XmlElement, edit: &TiffEdit) {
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
    dng: &mut (impl Read + Seek),
    existing: &TiffBlocks,
    beside: &XmlElement,
    edit: &TiffEdit,
) -> Result<NewBlocks> {
    let held = existing.whole_xmp_document()?.unwrap_or_else(new_document);
    let held_iim = existing
        .iim_block
        .as_deref()
        .filter(|_| edit.change.changes_fields());
    let before = metadata_inside(existing);
    let mut after = before.clone();
    edit.change.apply_to(&mut after);
    reject_a_new_unparseable_date(&after.fields, before.fields.date_created.as_deref())?;
    let mut document = edited_document(held.clone(), edit);
    if edit.change.changes(MetadataPart::Crop) && after.crop.stated_crop().is_some() {
        let mut shown = before.clone();
        overlay_sidecar(&mut shown, beside);
        check_the_crop(dng, existing, beside, shown.crop.stated_crop())?;
        state_that_the_preview_is_whole(&mut document, existing);
    }
    let iim_block = match held_iim {
        Some(block) if after.fields != before.fields => {
            let is_blank = block.iter().all(|&byte| byte == 0);
            let block = if is_blank { &[] } else { block };
            Some(changed_iim_block(
                &edit.change,
                &read_metadata(&document),
                block.to_vec(),
            )?)
        }
        _ => None,
    };
    let orientation = after
        .orientation
        .filter(|_| edit.change.changes(MetadataPart::Orientation))
        .map(|orientation| orientation as u16)
        .filter(|&turned| existing.orientation.is_some_and(|held| held != turned));
    Ok(NewBlocks {
        xmp_packet: (document != held)
            .then(|| packet_that_reads_back(&document))
            .transpose()?,
        iim_block,
        orientation,
    })
}

fn edited_document(mut document: XmlElement, edit: &TiffEdit) -> XmlElement {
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
