use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use photorig_core::Rating;

use super::*;
use crate::capture_time::xmp_capture_time;
use crate::dng_rewrite::{NewBlocks, rewritten_dng};
use crate::iim::encode_iim;
use crate::photo::read_photo_metadata;
use crate::xmp::PhotoMetadata;

pub(crate) fn packet(properties: &str) -> String {
    format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/">{properties}</rdf:Description></rdf:RDF></x:xmpmeta>"#
    )
}

pub(crate) fn iim_block() -> Vec<u8> {
    encode_iim(&MetadataFields {
        headline: Some("From IIM".into()),
        city: Some("IIM city".into()),
        ..MetadataFields::default()
    })
}

pub(crate) fn short(byte_order: Endian, value: u16) -> Vec<u8> {
    match byte_order {
        Endian::Little => value.to_le_bytes().to_vec(),
        Endian::Big => value.to_be_bytes().to_vec(),
    }
}

pub(crate) fn long(byte_order: Endian, value: u32) -> Vec<u8> {
    match byte_order {
        Endian::Little => value.to_le_bytes().to_vec(),
        Endian::Big => value.to_be_bytes().to_vec(),
    }
}

// A header and one IFD of (tag, type, value bytes); values past four bytes follow it.
pub(crate) fn tiff_holding(byte_order: Endian, entries: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
    let values_start = 8 + 2 + entries.len() * 12 + 4;
    let mut file = match byte_order {
        Endian::Little => b"II".to_vec(),
        Endian::Big => b"MM".to_vec(),
    };
    file.extend(short(byte_order, TIFF_MAGIC));
    file.extend(long(byte_order, 8));
    file.extend(short(byte_order, entries.len() as u16));
    let mut values: Vec<u8> = Vec::new();
    for (tag, type_code, value) in entries {
        let type_bytes = match type_code {
            3 => 2,
            4 => 4,
            _ => 1,
        };
        file.extend(short(byte_order, *tag));
        file.extend(short(byte_order, *type_code));
        file.extend(long(byte_order, (value.len() / type_bytes) as u32));
        if value.len() <= 4 {
            file.extend(value);
            file.resize(file.len() + 4 - value.len(), 0);
        } else {
            file.extend(long(byte_order, (values_start + values.len()) as u32));
            values.extend(value);
        }
    }
    file.extend(long(byte_order, 0));
    file.extend(values);
    file
}

// A width, the packet as BYTE and the IIM block as LONG.
pub(crate) fn dng(byte_order: Endian, xmp: &str, iim: &[u8]) -> Vec<u8> {
    let mut padded_iim = iim.to_vec();
    padded_iim.resize(iim.len().next_multiple_of(4), 0);
    tiff_holding(
        byte_order,
        &[
            (0x0100, 3, short(byte_order, 0)),
            (XMP_TAG, 1, xmp.as_bytes().to_vec()),
            (IPTC_TAG, 4, padded_iim),
        ],
    )
}

pub(crate) fn dng_beside(file: &[u8], sidecar: Option<&str>) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("L1000093.DNG");
    fs::write(&path, file).unwrap();
    if let Some(sidecar) = sidecar {
        fs::write(folder.path().join("L1000093.xmp"), sidecar).unwrap();
    }
    (folder, path)
}

fn inside_packet() -> String {
    packet("<photoshop:Headline>Inside</photoshop:Headline><xmp:Rating>3</xmp:Rating>")
}

type HeadlineCityRating<'a> = (Option<&'a str>, Option<&'a str>, u8);

#[test]
fn a_dng_is_read_from_inside_with_the_sidecar_standing_over_it() {
    let intact = dng(Endian::Little, &inside_packet(), &iim_block());
    let mut lost_ifd = intact.clone();
    lost_ifd[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    let beside =
        packet("<photoshop:Headline>Beside</photoshop:Headline><xmp:Rating>0</xmp:Rating>");
    let emptied = packet("<photoshop:City></photoshop:City>");
    let cases: [(&str, Vec<u8>, Option<&str>, HeadlineCityRating); 8] = [
        (
            "little endian",
            intact.clone(),
            None,
            (Some("Inside"), Some("IIM city"), 3),
        ),
        (
            "big endian",
            dng(Endian::Big, &inside_packet(), &iim_block()),
            None,
            (Some("Inside"), Some("IIM city"), 3),
        ),
        (
            "sidecar wins",
            intact.clone(),
            Some(&beside),
            (Some("Beside"), Some("IIM city"), 0),
        ),
        (
            "stated empty",
            intact.clone(),
            Some(&emptied),
            (Some("Inside"), None, 3),
        ),
        (
            "damaged packet",
            dng(Endian::Little, "<x:xmpmeta", &iim_block()),
            None,
            (Some("From IIM"), Some("IIM city"), 0),
        ),
        (
            "damaged IIM",
            dng(Endian::Little, &inside_packet(), b"not IIM"),
            None,
            (Some("Inside"), None, 3),
        ),
        (
            "damaged IFD",
            lost_ifd.clone(),
            Some(&beside),
            (Some("Beside"), None, 0),
        ),
        ("not a TIFF", b"not a raw".to_vec(), None, (None, None, 0)),
    ];

    for (name, file, sidecar, (headline, city, rating)) in cases {
        let (_folder, path) = dng_beside(&file, sidecar);

        let read = read_photo_metadata(&path).unwrap();

        assert_eq!(read.fields.headline.as_deref(), headline, "{name}");
        assert_eq!(read.fields.city.as_deref(), city, "{name}");
        assert_eq!(read.rating, Rating::new(rating).unwrap(), "{name}");
    }
}

#[test]
fn a_dng_shows_the_crop_and_capture_time_inside_it_until_the_sidecar_states_others() {
    let inside = packet(
        "<photoshop:DateCreated>2021-10-25T07:57:10.25</photoshop:DateCreated><crs:HasCrop>True</crs:HasCrop><crs:CropLeft>0.1</crs:CropLeft><crs:CropTop>0.1</crs:CropTop><crs:CropRight>0.9</crs:CropRight><crs:CropBottom>0.9</crs:CropBottom>",
    );
    let (folder, path) = dng_beside(&dng(Endian::Little, &inside, &[]), None);
    assert_eq!(read_photo_metadata(&path).unwrap().crop.unwrap().left, 0.1);
    assert_eq!(
        xmp_capture_time(&path).unwrap().to_string(),
        "2021-10-25 07:57:10.250"
    );

    // Another of the three date properties than the file's, which must still win.
    let beside = packet(
        "<xmp:CreateDate>2022-01-02T03:04:05</xmp:CreateDate><crs:HasCrop>False</crs:HasCrop>",
    );
    fs::write(folder.path().join("L1000093.xmp"), beside).unwrap();

    assert_eq!(read_photo_metadata(&path).unwrap().crop, None);
    assert_eq!(
        xmp_capture_time(&path).unwrap().to_string(),
        "2022-01-02 03:04:05"
    );
}

#[test]
fn only_a_sidecar_crops_a_dng_whose_previews_adobe_rendered() {
    let cropped = "<crs:HasCrop>True</crs:HasCrop><crs:CropLeft>0.1</crs:CropLeft><crs:CropTop>0.1</crs:CropTop><crs:CropRight>0.9</crs:CropRight><crs:CropBottom>0.9</crs:CropBottom>";
    let cases = [
        ("Adobe Photoshop Lightroom Classic", None, None),
        ("Adobe DNG Converter", Some(packet(cropped)), Some(0.1)),
        ("Another Developer 2.1", None, Some(0.1)),
    ];
    for (application, sidecar, left) in cases {
        let file = tiff_holding(
            Endian::Little,
            &[
                (XMP_TAG, 1, packet(cropped).into_bytes()),
                (
                    PREVIEW_APPLICATION_NAME_TAG,
                    2,
                    format!("{application}\0").into_bytes(),
                ),
            ],
        );
        let (_folder, path) = dng_beside(&file, sidecar.as_deref());

        let read = read_photo_metadata(&path).unwrap();

        assert_eq!(read.crop.map(|crop| crop.left), left, "{application}");
    }
}

fn rewrite_ignoring_damage(file: &[u8]) {
    let _ = rewritten_dng(file, |existing| {
        existing.whole_xmp_document()?;
        existing.whole_iim_block()?;
        Ok(NewBlocks {
            xmp_packet: Some(packet("").into_bytes()),
            iim_block: Some(iim_block()),
            orientation: Some(6),
        })
    });
}

fn read_ignoring_damage(file: &[u8]) {
    let blocks = blocks_of(&mut Cursor::new(file)).unwrap();
    let _ = blocks.xmp_document();
    let _ = blocks.iim_fields();
}

pub(crate) fn xorshift_below(state: &mut u64, limit: usize) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state % limit as u64) as usize
}

#[test]
fn never_panics_on_a_truncated_or_corrupted_dng() {
    let mut random_state = 0x2545_F491_4F6C_DD1Du64;
    for byte_order in [Endian::Little, Endian::Big] {
        let intact = dng(byte_order, &inside_packet(), &iim_block());
        for truncated_length in 0..intact.len() {
            read_ignoring_damage(&intact[..truncated_length]);
            rewrite_ignoring_damage(&intact[..truncated_length]);
        }
        for _ in 0..2000 {
            let mut corrupted = intact.clone();
            for _ in 0..4 {
                let position = xorshift_below(&mut random_state, corrupted.len());
                corrupted[position] = xorshift_below(&mut random_state, 256) as u8;
            }
            read_ignoring_damage(&corrupted);
            rewrite_ignoring_damage(&corrupted);
        }
    }
}

#[test]
fn reads_the_metadata_inside_a_converted_sample_dng() {
    let converted = std::env::var_os("PHOTORIG_RAW_SAMPLES")
        .and_then(|samples| fs::read_dir(Path::new(&samples).join("dng")).ok())
        .and_then(|entries| {
            entries.flatten().map(|entry| entry.path()).find(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("Adobe_Converter"))
            })
        });
    let Some(converted) = converted else {
        eprintln!("no converted sample DNG; skipping");
        return;
    };

    let read: PhotoMetadata = read_photo_metadata(&converted).unwrap();

    assert!(read.fields.creator.is_some());
    assert_eq!(
        read.fields.date_created.as_deref(),
        Some("2017-01-05T13:52:55.96")
    );
}
