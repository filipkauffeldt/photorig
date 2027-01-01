use std::ops::Range;

use super::maker_note::{MakerNote, VendorNote};
use super::previews::{jpeg_preview_spanning, sort_smallest_first_without_duplicates};
use super::{Directories, ExifDirectory, HevcPicture, Preview, PreviewKind, RawInfo, describe};
use crate::Result;
use crate::tiff::{Source, Tiff, none_if_damaged};

use super::iso_boxes::{IsoBox, find, find_uuid, read_children, require, require_uuid};

// Canon EOS R5 CR3 fixture.
const FILE_TYPE_POSITION: u64 = 4;
const CANON_RAW_FILE_TYPE: &[u8; 8] = b"ftypcrx ";
const CANON_METADATA_UUID: [u8; 16] = [
    0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B, 0x6A, 0x48,
];
const CANON_PREVIEW_UUID: [u8; 16] = [
    0xEA, 0xF4, 0x2B, 0x5E, 0x1C, 0x98, 0x4B, 0x88, 0xB9, 0xFB, 0xB7, 0xDC, 0x40, 0x6E, 0x4D, 0x16,
];
// https://exiftool.org/TagNames/Canon.html#uuid: the XMP box is a top-level one with Adobe's XMP UUID.
const XMP_UUID: [u8; 16] = [
    0xBE, 0x7A, 0xCF, 0xCB, 0x97, 0xA9, 0x42, 0xE8, 0x9C, 0x71, 0x99, 0x94, 0x91, 0xE3, 0xAF, 0xAC,
];
const PREVIEW_UUID_HEADER_LENGTH: u64 = 8;
const CAMERA_TIFF_BOX: &str = "CMT1";
const EXIF_TIFF_BOX: &str = "CMT2";
const MAKER_NOTE_TIFF_BOX: &str = "CMT3";
const THUMBNAIL_BOX: &str = "THMB";
const PREVIEW_BOX: &str = "PRVW";
const THUMBNAIL_JPEG_LENGTH_POSITION: u64 = 8;
const PREVIEW_JPEG_LENGTH_POSITION: u64 = 12;
const BOXED_JPEG_POSITION: u64 = 16;
// Observed in EOS R5 Mark II and R8 files.
const HEVC_BOX_KIND: &[u8; 4] = b"CISZ";
const HEVC_BOX_KIND_POSITION: u64 = BOXED_JPEG_POSITION + 4;

// ISO/IEC 14496-12 box type codes and sample table fields.
const MOVIE_BOX: &str = "moov";
const TRACK_BOX: &str = "trak";
const MEDIA_BOX: &str = "mdia";
const MEDIA_INFO_BOX: &str = "minf";
const SAMPLE_TABLE_BOX: &str = "stbl";
const SAMPLE_SIZE_BOX: &str = "stsz";
const CHUNK_OFFSET_64_BOX: &str = "co64";
const CHUNK_OFFSET_32_BOX: &str = "stco";
const FIRST_TRACK_PATH: [&str; 4] = [TRACK_BOX, MEDIA_BOX, MEDIA_INFO_BOX, SAMPLE_TABLE_BOX];
const UNIFORM_SAMPLE_LENGTH_POSITION: u64 = 4;
const FIRST_SAMPLE_LENGTH_POSITION: u64 = 12;
const FIRST_CHUNK_OFFSET_POSITION: u64 = 8;

struct TiffBoxes {
    camera_tiff: IsoBox,
    exif_tiff: Option<IsoBox>,
    maker_note_tiff: Option<IsoBox>,
}

struct CanonBoxes {
    tiffs: TiffBoxes,
    thumbnail: Option<IsoBox>,
    preview: Option<IsoBox>,
    first_track_sample: Option<Range<u64>>,
}

pub(super) fn is_canon_cr3(source: &mut impl Source) -> Result<bool> {
    let mut file_type = [0; CANON_RAW_FILE_TYPE.len()];
    if !source.contains(FILE_TYPE_POSITION, file_type.len() as u64) {
        return Ok(false);
    }
    source.read_at(FILE_TYPE_POSITION, &mut file_type)?;
    Ok(&file_type == CANON_RAW_FILE_TYPE)
}

pub(super) fn read_canon_cr3(source: &mut impl Source) -> Result<RawInfo> {
    let canon_boxes = locate_canon_boxes(source)?;
    let directories = read_metadata_directories(source, &canon_boxes.tiffs)?;
    let previews = read_embedded_jpegs(source, &canon_boxes)?;
    let hevc_picture = match previews.is_empty() {
        true => find_hevc_picture(source, canon_boxes.thumbnail.as_ref())?,
        false => None,
    };
    Ok(RawInfo {
        hevc_picture,
        ..describe(source, &directories, previews)?
    })
}

// A raw shot in HDR PQ holds its pictures as HEVC: where a JPEG would be, the thumbnail box
// holds a box of this kind.
fn find_hevc_picture(
    source: &mut impl Source,
    thumbnail: Option<&IsoBox>,
) -> Result<Option<HevcPicture>> {
    let Some(thumbnail) = thumbnail.filter(|thumbnail| thumbnail.holds(HEVC_BOX_KIND_POSITION, 4))
    else {
        return Ok(None);
    };
    let kind = thumbnail.read_u32(source, HEVC_BOX_KIND_POSITION)?;
    Ok((kind.to_be_bytes() == *HEVC_BOX_KIND).then_some(HevcPicture { stamp: None }))
}

pub(super) fn read_cr3_directories(source: &mut impl Source) -> Result<Directories> {
    let top_level = read_children(source, 0..source.byte_length())?;
    let movie = read_movie(source, &top_level)?;
    let tiffs = tiff_boxes_in(&read_canon_metadata(source, &movie)?)?;
    read_metadata_directories(source, &tiffs)
}

pub(super) fn read_canon_movie(
    source: &mut impl Source,
    movie: &[IsoBox],
) -> Result<Option<RawInfo>> {
    let Some(metadata_box) = find_uuid(source, movie, CANON_METADATA_UUID)? else {
        return Ok(None);
    };
    let metadata = read_children(source, metadata_box.body)?;
    let directories = read_metadata_directories(source, &tiff_boxes_in(&metadata)?)?;
    describe(source, &directories, Vec::new()).map(Some)
}

pub(super) fn read_canon_movie_thumbnail(
    source: &mut impl Source,
    movie: &[IsoBox],
) -> Result<Option<Preview>> {
    let Some(metadata_box) = find_uuid(source, movie, CANON_METADATA_UUID)? else {
        return Ok(None);
    };
    let metadata = read_children(source, metadata_box.body)?;
    read_boxed_jpeg(
        source,
        find(&metadata, THUMBNAIL_BOX),
        THUMBNAIL_JPEG_LENGTH_POSITION,
        PreviewKind::ThumbnailBox,
    )
}

pub(super) fn locate_xmp_box(source: &mut impl Source) -> Result<Option<Range<u64>>> {
    let top_level = read_children(source, 0..source.byte_length())?;
    Ok(find_uuid(source, &top_level, XMP_UUID)?.map(|xmp_box| xmp_box.body))
}

fn locate_canon_boxes(source: &mut impl Source) -> Result<CanonBoxes> {
    let top_level = read_children(source, 0..source.byte_length())?;
    let movie = read_movie(source, &top_level)?;
    let metadata = read_canon_metadata(source, &movie)?;
    Ok(CanonBoxes {
        tiffs: tiff_boxes_in(&metadata)?,
        thumbnail: find(&metadata, THUMBNAIL_BOX).cloned(),
        preview: none_if_damaged(locate_preview(source, &top_level))?.flatten(),
        first_track_sample: none_if_damaged(locate_first_track_sample(source, &movie))?.flatten(),
    })
}

fn read_movie(source: &mut impl Source, top_level: &[IsoBox]) -> Result<Vec<IsoBox>> {
    let movie_box = require(top_level, MOVIE_BOX)?;
    read_children(source, movie_box.body.clone())
}

fn read_canon_metadata(source: &mut impl Source, movie: &[IsoBox]) -> Result<Vec<IsoBox>> {
    let metadata_box = require_uuid(source, movie, CANON_METADATA_UUID, "Canon metadata")?;
    read_children(source, metadata_box.body)
}

fn tiff_boxes_in(metadata: &[IsoBox]) -> Result<TiffBoxes> {
    Ok(TiffBoxes {
        camera_tiff: require(metadata, CAMERA_TIFF_BOX)?.clone(),
        exif_tiff: find(metadata, EXIF_TIFF_BOX).cloned(),
        maker_note_tiff: find(metadata, MAKER_NOTE_TIFF_BOX).cloned(),
    })
}

fn locate_preview(source: &mut impl Source, top_level: &[IsoBox]) -> Result<Option<IsoBox>> {
    let Some(preview_uuid) = find_uuid(source, top_level, CANON_PREVIEW_UUID)? else {
        return Ok(None);
    };
    let contents_start = preview_uuid.body.start + PREVIEW_UUID_HEADER_LENGTH;
    let contents = read_children(source, contents_start..preview_uuid.body.end)?;
    Ok(find(&contents, PREVIEW_BOX).cloned())
}

fn locate_first_track_sample(
    source: &mut impl Source,
    movie: &[IsoBox],
) -> Result<Option<Range<u64>>> {
    let Some(sample_table) = descend(source, movie, &FIRST_TRACK_PATH)? else {
        return Ok(None);
    };
    let sample_length = read_first_sample_length(source, &sample_table)?;
    let chunk_offset = read_first_chunk_offset(source, &sample_table)?;
    Ok(chunk_offset
        .zip(sample_length)
        .and_then(|(offset, length)| Some(offset..offset.checked_add(length)?)))
}

fn descend(
    source: &mut impl Source,
    boxes: &[IsoBox],
    path: &[&str],
) -> Result<Option<Vec<IsoBox>>> {
    let mut level = boxes.to_vec();
    for kind in path {
        let Some(found) = find(&level, kind) else {
            return Ok(None);
        };
        level = read_children(source, found.body.clone())?;
    }
    Ok(Some(level))
}

fn read_first_sample_length(
    source: &mut impl Source,
    sample_table: &[IsoBox],
) -> Result<Option<u64>> {
    let Some(sample_lengths) = find(sample_table, SAMPLE_SIZE_BOX) else {
        return Ok(None);
    };
    let length = match sample_lengths.read_u32(source, UNIFORM_SAMPLE_LENGTH_POSITION)? {
        0 => sample_lengths.read_u32(source, FIRST_SAMPLE_LENGTH_POSITION)?,
        uniform => uniform,
    };
    Ok(Some(u64::from(length)))
}

fn read_first_chunk_offset(
    source: &mut impl Source,
    sample_table: &[IsoBox],
) -> Result<Option<u64>> {
    if let Some(wide_offsets) = find(sample_table, CHUNK_OFFSET_64_BOX) {
        return Ok(Some(
            wide_offsets.read_u64(source, FIRST_CHUNK_OFFSET_POSITION)?,
        ));
    }
    match find(sample_table, CHUNK_OFFSET_32_BOX) {
        Some(offsets) => Ok(Some(u64::from(
            offsets.read_u32(source, FIRST_CHUNK_OFFSET_POSITION)?,
        ))),
        None => Ok(None),
    }
}

fn read_metadata_directories(
    source: &mut impl Source,
    tiff_boxes: &TiffBoxes,
) -> Result<Directories> {
    let camera_header = Tiff::open(source, tiff_boxes.camera_tiff.body.start)?;
    let main_ifd = camera_header
        .tiff
        .read_ifd(source, camera_header.first_ifd_offset)?;
    let exif = read_tiff_box(source, tiff_boxes.exif_tiff.as_ref())?;
    let maker_note = read_tiff_box(source, tiff_boxes.maker_note_tiff.as_ref())?;
    Ok(Directories {
        tiff: camera_header.tiff,
        magic: camera_header.magic,
        main_ifd_offset: camera_header.first_ifd_offset,
        main_ifd,
        exif,
        vendor_note: maker_note
            .map(|ExifDirectory { tiff, ifd }| VendorNote::Canon(MakerNote { tiff, ifd })),
    })
}

fn read_tiff_box(
    source: &mut impl Source,
    tiff_box: Option<&IsoBox>,
) -> Result<Option<ExifDirectory>> {
    let Some(tiff_box) = tiff_box else {
        return Ok(None);
    };
    none_if_damaged(read_first_directory(source, tiff_box))
}

fn read_first_directory(source: &mut impl Source, tiff_box: &IsoBox) -> Result<ExifDirectory> {
    let header = Tiff::open(source, tiff_box.body.start)?;
    let ifd = header.tiff.read_ifd(source, header.first_ifd_offset)?;
    Ok(ExifDirectory {
        tiff: header.tiff,
        ifd,
    })
}

fn read_embedded_jpegs(source: &mut impl Source, canon_boxes: &CanonBoxes) -> Result<Vec<Preview>> {
    let thumbnail = read_boxed_jpeg(
        source,
        canon_boxes.thumbnail.as_ref(),
        THUMBNAIL_JPEG_LENGTH_POSITION,
        PreviewKind::ThumbnailBox,
    )?;
    let preview = read_boxed_jpeg(
        source,
        canon_boxes.preview.as_ref(),
        PREVIEW_JPEG_LENGTH_POSITION,
        PreviewKind::PreviewBox,
    )?;
    let full_size = read_first_track_jpeg(source, canon_boxes.first_track_sample.as_ref())?;
    let mut previews: Vec<Preview> = [thumbnail, preview, full_size]
        .into_iter()
        .flatten()
        .collect();
    sort_smallest_first_without_duplicates(&mut previews);
    Ok(previews)
}

fn read_boxed_jpeg(
    source: &mut impl Source,
    jpeg_box: Option<&IsoBox>,
    length_position: u64,
    kind: PreviewKind,
) -> Result<Option<Preview>> {
    let Some(jpeg_box) = jpeg_box else {
        return Ok(None);
    };
    let Some(jpeg_length) = none_if_damaged(jpeg_box.read_u32(source, length_position))? else {
        return Ok(None);
    };
    let jpeg_length = u64::from(jpeg_length);
    if !jpeg_box.holds(BOXED_JPEG_POSITION, jpeg_length) {
        return Ok(None);
    }
    let jpeg_start = jpeg_box.body.start + BOXED_JPEG_POSITION;
    jpeg_preview_spanning(source, kind, jpeg_start, jpeg_length)
}

fn read_first_track_jpeg(
    source: &mut impl Source,
    sample: Option<&Range<u64>>,
) -> Result<Option<Preview>> {
    match sample {
        Some(sample) => jpeg_preview_spanning(
            source,
            PreviewKind::FirstTrack,
            sample.start,
            sample.end - sample.start,
        ),
        None => Ok(None),
    }
}
