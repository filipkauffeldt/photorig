use std::ops::Range;

use chrono::NaiveDateTime;
use photorig_core::CameraInfo;

use super::super::canon_cr3::read_canon_movie;
use super::super::iso_boxes::{IsoBox, find, read_children};
use super::super::{RawInfo, describe, read_directories, read_exif_of_jpeg};
use crate::Result;
use crate::tiff::{ByteOrder, Magic, Source, Tiff, TiffHeader, none_if_damaged};

const USER_DATA_BOX: &str = "udta";

// https://exiftool.org/TagNames/Nikon.html#NCTG: the box and its tag numbers.
const NIKON_TAGS_PATH: [&str; 2] = ["NCDT", "NCTG"];
const NIKON_MAKE: u32 = 0x0001;
const NIKON_MODEL: u32 = 0x0002;
const NIKON_CREATE_DATE: u32 = 0x0011;
const NIKON_DATE_TIME_ORIGINAL: u32 = 0x0012;
// An NCTG record is a u32 tag, a u16 EXIF format and a u16 count, then the values.
const NIKON_RECORD_HEADER_BYTES: usize = 8;
const EXIF_ASCII_FORMAT: u16 = 2;
// The text tags read here come first, and the whole box of a real clip is a few kilobytes.
const MOST_NIKON_TAG_BYTES: u64 = 64 * 1024;

// https://exiftool.org/TagNames/Canon.html#UserData: the version names the maker, then the model
// and the thumbnail with its EXIF.
const CANON_VERSION_BOX: &str = "CNCV";
const CANON_MODEL_BOX: &str = "CNMN";
const CANON_THUMBNAIL_PATH: [&str; 2] = ["CNTH", "CNDA"];
const MOST_CANON_MODEL_BYTES: u64 = 256;

// https://exiftool.org/TagNames/FujiFilm.html#MOV: MVTG holds, after 16 bytes, a little-endian
// directory without a TIFF header whose offsets count from the directory.
const FUJIFILM_TAGS_BOX: &str = "MVTG";
const FUJIFILM_DIRECTORY_POSITION: u64 = 16;

// https://exiftool.org/TagNames/Panasonic.html#PANA: where the EXIF JPEG starts, by model.
const PANASONIC_BOX: &str = "PANA";
const PANASONIC_EXIF_POSITIONS: [u64; 2] = [0x4068, 0x4080];

// https://exiftool.org/TagNames/Sony.html#NonRealTimeMeta: XML in a `meta` box beside the movie.
const METADATA_BOX: &str = "meta";
const XML_BOX: &str = "xml ";
// ISO/IEC 14496-12, 4.2: the version and flags before a full box's contents.
const FULL_BOX_HEADER_BYTES: u64 = 4;
const SONY_MODEL_ATTRIBUTE: &str = "modelName=\"";
const SONY_CREATION_TIME_ATTRIBUTE: &str = "<CreationDate value=\"";
const DATE_AND_TIME_LENGTH: usize = "2026-12-01T11:30:00".len();
const MOST_SONY_XML_BYTES: u64 = 64 * 1024;

pub(super) struct MakerFacts {
    pub(super) camera_time: Option<NaiveDateTime>,
    pub(super) camera: CameraInfo,
}

impl From<RawInfo> for MakerFacts {
    fn from(info: RawInfo) -> Self {
        Self {
            camera_time: info.capture_time,
            camera: info.camera,
        }
    }
}

#[derive(Clone, Copy)]
enum MakersBoxes {
    Nikon,
    CanonTiffBlocks,
    CanonUserData,
    Fujifilm,
    Panasonic,
    Sony,
}

const EVERY_MAKER: [MakersBoxes; 6] = [
    MakersBoxes::Nikon,
    MakersBoxes::CanonTiffBlocks,
    MakersBoxes::CanonUserData,
    MakersBoxes::Fujifilm,
    MakersBoxes::Panasonic,
    MakersBoxes::Sony,
];

pub(super) fn read_maker_facts(
    source: &mut impl Source,
    top_level: &[IsoBox],
    movie: &[IsoBox],
    header_time: Option<NaiveDateTime>,
) -> Result<Option<MakerFacts>> {
    let user_data = none_if_damaged(read_user_data(source, movie))?.unwrap_or_default();
    for maker in EVERY_MAKER {
        let facts = match maker {
            MakersBoxes::Nikon => read_nikon_tags(source, &user_data),
            MakersBoxes::CanonTiffBlocks => {
                read_canon_movie(source, movie).map(|info| info.map(MakerFacts::from))
            }
            MakersBoxes::CanonUserData => read_canon_user_data(source, &user_data, header_time),
            MakersBoxes::Fujifilm => read_fujifilm_tags(source, &user_data),
            MakersBoxes::Panasonic => read_panasonic_exif(source, &user_data),
            MakersBoxes::Sony => read_sony_xml(source, top_level),
        };
        if let Some(facts) = none_if_damaged(facts)?.flatten() {
            return Ok(Some(facts));
        }
    }
    Ok(None)
}

pub(super) fn read_user_data(source: &mut impl Source, movie: &[IsoBox]) -> Result<Vec<IsoBox>> {
    match find(movie, USER_DATA_BOX) {
        Some(user_data) => read_children(source, user_data.body.clone()),
        None => Ok(Vec::new()),
    }
}

fn read_nikon_tags(source: &mut impl Source, user_data: &[IsoBox]) -> Result<Option<MakerFacts>> {
    let Some(tags) = descend(source, user_data, &NIKON_TAGS_PATH)? else {
        return Ok(None);
    };
    let records = read_up_to(source, tags, MOST_NIKON_TAG_BYTES)?;
    let text_of = |wanted: u32| nikon_text(&records, wanted);
    Ok(Some(MakerFacts {
        camera_time: text_of(NIKON_DATE_TIME_ORIGINAL)
            .or_else(|| text_of(NIKON_CREATE_DATE))
            .and_then(|text| NaiveDateTime::parse_from_str(&text, "%Y:%m:%d %H:%M:%S").ok()),
        camera: CameraInfo {
            model: text_of(NIKON_MODEL).or_else(|| text_of(NIKON_MAKE)),
            serial: None,
        },
    }))
}

fn nikon_text(mut records: &[u8], wanted: u32) -> Option<String> {
    while let Some((header, rest)) = records.split_at_checked(NIKON_RECORD_HEADER_BYTES) {
        let [a, b, c, d, format_high, format_low, count_high, count_low] =
            header.try_into().expect("a record header is eight bytes");
        let tag = u32::from_be_bytes([a, b, c, d]);
        let format = u16::from_be_bytes([format_high, format_low]);
        let count = usize::from(u16::from_be_bytes([count_high, count_low]));
        let (value, following) = rest.split_at_checked(count * exif_format_bytes(format)?)?;
        if tag == wanted && format == EXIF_ASCII_FORMAT {
            return text_up_to_the_first_nul(value);
        }
        records = following;
    }
    None
}

// TIFF 6.0 section 2 and EXIF: the size of one value of each format.
fn exif_format_bytes(format: u16) -> Option<usize> {
    match format {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

fn read_canon_user_data(
    source: &mut impl Source,
    user_data: &[IsoBox],
    header_time: Option<NaiveDateTime>,
) -> Result<Option<MakerFacts>> {
    if find(user_data, CANON_VERSION_BOX).is_none() {
        return Ok(None);
    }
    let from_thumbnail = match descend(source, user_data, &CANON_THUMBNAIL_PATH)? {
        Some(thumbnail) => read_exif_facts(source, thumbnail)?,
        None => None,
    };
    let (camera_time, mut camera) = from_thumbnail
        .map(|facts| (facts.camera_time, facts.camera))
        .unwrap_or_default();
    if camera.model.is_none()
        && let Some(model) = find(user_data, CANON_MODEL_BOX)
    {
        let model = read_up_to(source, model.body.clone(), MOST_CANON_MODEL_BYTES)?;
        camera.model = text_up_to_the_first_nul(&model);
    }
    Ok(Some(MakerFacts {
        // Canon writes the movie header's time on the camera's own clock, not in UTC.
        camera_time: camera_time.or(header_time),
        camera,
    }))
}

fn read_fujifilm_tags(
    source: &mut impl Source,
    user_data: &[IsoBox],
) -> Result<Option<MakerFacts>> {
    let Some(header) = fujifilm_tags_header(user_data) else {
        return Ok(None);
    };
    let directories = read_directories(source, header)?;
    Ok(Some(describe(source, &directories, Vec::new())?.into()))
}

pub(super) fn fujifilm_tags_header(user_data: &[IsoBox]) -> Option<TiffHeader> {
    let tags = find(user_data, FUJIFILM_TAGS_BOX)
        .filter(|tags| tags.holds(FUJIFILM_DIRECTORY_POSITION, 0))?;
    Some(TiffHeader {
        tiff: Tiff {
            base: tags.body.start + FUJIFILM_DIRECTORY_POSITION,
            byte_order: ByteOrder::Little,
        },
        first_ifd_offset: 0,
        magic: Magic::Tiff,
    })
}

fn read_panasonic_exif(
    source: &mut impl Source,
    user_data: &[IsoBox],
) -> Result<Option<MakerFacts>> {
    let Some(panasonic) = find(user_data, PANASONIC_BOX) else {
        return Ok(None);
    };
    for position in PANASONIC_EXIF_POSITIONS {
        if !panasonic.holds(position, 0) {
            continue;
        }
        let jpeg = panasonic.body.start + position..panasonic.body.end;
        if let Some(facts) = read_exif_facts(source, jpeg)? {
            return Ok(Some(facts));
        }
    }
    Ok(None)
}

fn read_exif_facts(source: &mut impl Source, jpeg: Range<u64>) -> Result<Option<MakerFacts>> {
    let exif = read_exif_of_jpeg(source, jpeg.start, jpeg.end - jpeg.start)?;
    Ok(exif.map(MakerFacts::from))
}

fn read_sony_xml(source: &mut impl Source, top_level: &[IsoBox]) -> Result<Option<MakerFacts>> {
    let Some(metadata) = find(top_level, METADATA_BOX) else {
        return Ok(None);
    };
    let contents = metadata.body.start + FULL_BOX_HEADER_BYTES..metadata.body.end;
    let children = read_children(source, contents)?;
    let Some(xml_box) = find(&children, XML_BOX) else {
        return Ok(None);
    };
    let bytes = read_up_to(source, xml_box.body.clone(), MOST_SONY_XML_BYTES)?;
    let xml = String::from_utf8_lossy(&bytes);
    let model = attribute_value(&xml, SONY_MODEL_ATTRIBUTE);
    let camera_time = attribute_value(&xml, SONY_CREATION_TIME_ATTRIBUTE)
        .and_then(|stated| stated.get(..DATE_AND_TIME_LENGTH))
        .and_then(|clock| clock.parse().ok());
    Ok(
        (model.is_some() || camera_time.is_some()).then(|| MakerFacts {
            camera_time,
            camera: CameraInfo {
                model: model.map(str::to_owned),
                serial: None,
            },
        }),
    )
}

fn attribute_value<'xml>(xml: &'xml str, opening: &str) -> Option<&'xml str> {
    let (_, after_opening) = xml.split_once(opening)?;
    let (value, _) = after_opening.split_once('"')?;
    Some(value).filter(|value| !value.is_empty())
}

fn text_up_to_the_first_nul(bytes: &[u8]) -> Option<String> {
    let text = bytes.split(|&byte| byte == 0).next().unwrap_or_default();
    let text = String::from_utf8_lossy(text).trim().to_owned();
    Some(text).filter(|text| !text.is_empty())
}

pub(super) fn descend(
    source: &mut impl Source,
    boxes: &[IsoBox],
    path: &[&str],
) -> Result<Option<Range<u64>>> {
    let mut level = boxes.to_vec();
    let mut body = None;
    for kind in path {
        let Some(found) = find(&level, kind) else {
            return Ok(None);
        };
        body = Some(found.body.clone());
        level = read_children(source, found.body.clone())?;
    }
    Ok(body)
}

fn read_up_to(source: &mut impl Source, body: Range<u64>, most_bytes: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![0; (body.end - body.start).min(most_bytes) as usize];
    source.read_at(body.start, &mut bytes)?;
    Ok(bytes)
}
