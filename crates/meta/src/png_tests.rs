use std::fs;
use std::path::{Path, PathBuf};

use miniz_oxide::deflate::compress_to_vec_zlib;
use photorig_core::{Orientation, Rating};

use super::*;
use crate::capture_time::Endian;
use crate::photo::{read_photo_metadata, write_metadata_change};
use crate::tiff::tests::{short, tiff_holding};
use crate::tiff::{DESCRIPTION_TAG, ORIENTATION_TAG};
use crate::xmp::{PhotoMetadata, packet_for, parse_xmp, read_metadata};
use crate::{CopyWithMetadata, MetadataChange, copy_with_metadata_inside};

const ASCII: u16 = 2;
const SHORT: u16 = 3;
// PNG §11.2.2: width 4, height 3, 8 bits of RGB.
const HEADER: [u8; 13] = [0, 0, 0, 4, 0, 0, 0, 3, 8, 2, 0, 0, 0];

fn png(chunks: &[Vec<u8>]) -> Vec<u8> {
    [
        SIGNATURE,
        &chunk_of(*b"IHDR", &HEADER),
        &chunks.concat(),
        &chunk_of(*b"IEND", &[]),
    ]
    .concat()
}

fn picture_data() -> Vec<u8> {
    chunk_of(*b"IDAT", b"packed pixels")
}

fn comment() -> Vec<u8> {
    chunk_of(*b"tEXt", b"Comment\0stays as it is")
}

fn old_packet() -> Vec<u8> {
    let mut metadata = PhotoMetadata::default();
    metadata.fields.description = Some("Old caption".into());
    metadata.fields.headline = Some("Old headline".into());
    packet_for(&metadata).into_bytes()
}

fn xmp_chunk(packet: &[u8]) -> Vec<u8> {
    chunk_of(*b"iTXt", &[XMP_TEXT_HEADER, packet].concat())
}

fn compressed_xmp_chunk() -> Vec<u8> {
    let header = [XMP_KEYWORD, &[1, DEFLATE, 0, 0]].concat();
    let text = compress_to_vec_zlib(&old_packet(), 6);
    chunk_of(*b"iTXt", &[header, text].concat())
}

fn camera_data() -> Vec<u8> {
    let exif = tiff_holding(
        Endian::Big,
        &[
            (DESCRIPTION_TAG, ASCII, b"Old caption\0".to_vec()),
            (ORIENTATION_TAG, SHORT, short(Endian::Big, 1)),
        ],
    );
    chunk_of(*b"eXIf", &exif)
}

// every chunk as its bytes, and whatever follows the last
fn chunks_of(file: &[u8]) -> (Vec<&[u8]>, &[u8]) {
    let mut chunks = Vec::new();
    let mut rest = &file[SIGNATURE.len()..];
    while chunks
        .last()
        .is_none_or(|chunk: &&[u8]| kind(chunk) != b"IEND")
    {
        let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let (chunk, after) = rest.split_at(length + 12);
        chunks.push(chunk);
        rest = after;
    }
    (chunks, rest)
}

fn kind(chunk: &[u8]) -> &[u8] {
    &chunk[4..8]
}

fn data(chunk: &[u8]) -> &[u8] {
    &chunk[8..chunk.len() - 4]
}

fn is_xmp(chunk: &[u8]) -> bool {
    data(chunk).starts_with(XMP_KEYWORD)
}

fn saved_as(name: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    fs::write(&path, bytes).unwrap();
    (folder, path)
}

fn sidecar_beside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".xmp");
    name.into()
}

fn change_saved_to(path: &Path, edit: impl FnOnce(&mut PhotoMetadata)) -> Result<()> {
    let before = read_photo_metadata(path).unwrap();
    let mut after = before.clone();
    edit(&mut after);
    write_metadata_change(path, &MetadataChange::between(&before, &after))
}

#[test]
fn a_caption_goes_into_one_xmp_chunk_after_the_header_and_every_other_chunk_stays() {
    let zipped = compress_to_vec_zlib(&old_packet(), 6);
    let ztxt = chunk_of(*b"zTXt", &[XMP_KEYWORD, &[DEFLATE], &zipped].concat());
    let text = chunk_of(*b"tEXt", &[XMP_KEYWORD, &old_packet()].concat());
    let animated = [
        chunk_of(*b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]),
        chunk_of(*b"fcTL", &[0; 26]),
        picture_data(),
        chunk_of(*b"fcTL", &[1; 26]),
        chunk_of(*b"fdAT", b"the second frame"),
    ]
    .concat();
    let other_text = chunk_of(*b"iTXt", b"Comment\0\0\0\0\0stays as it is");
    let cases: [(&str, Vec<u8>, bool); 9] = [
        ("no XMP", png(&[comment(), picture_data()]), false),
        (
            "XMP after another text of its kind",
            png(&[other_text, xmp_chunk(&old_packet()), picture_data()]),
            true,
        ),
        (
            "XMP before the picture",
            png(&[comment(), xmp_chunk(&old_packet()), picture_data()]),
            true,
        ),
        (
            "XMP after the picture",
            png(&[picture_data(), xmp_chunk(&old_packet()), comment()]),
            true,
        ),
        (
            "compressed",
            png(&[compressed_xmp_chunk(), picture_data()]),
            true,
        ),
        ("zTXt", png(&[ztxt, picture_data()]), true),
        ("tEXt", png(&[picture_data(), text]), true),
        ("animated", png(&[animated]), false),
        (
            "bytes after the end",
            [png(&[picture_data()]), b"appended".to_vec()].concat(),
            false,
        ),
    ];
    for (name, original, had_a_headline) in cases {
        let (_folder, path) = saved_as("a.png", &original);

        change_saved_to(&path, |metadata| {
            metadata.fields.description = Some("New caption".into());
        })
        .unwrap();

        let written = fs::read(&path).unwrap();
        let ((old_chunks, old_rest), (new_chunks, new_rest)) =
            (chunks_of(&original), chunks_of(&written));
        let others = |chunks: &[&[u8]]| -> Vec<Vec<u8>> {
            let kept = chunks.iter().filter(|chunk| !is_xmp(chunk));
            kept.map(|chunk| chunk.to_vec()).collect()
        };
        assert_eq!(others(&new_chunks), others(&old_chunks), "{name}");
        assert_eq!(new_rest, old_rest, "{name}");
        let xmp_count = new_chunks.iter().filter(|chunk| is_xmp(chunk)).count();
        assert_eq!(xmp_count, 1, "{name}");
        // the one after the header
        let chunk = new_chunks[1];
        assert!(is_xmp(chunk), "{name}");
        assert!(data(chunk).starts_with(XMP_TEXT_HEADER), "{name}");
        assert_eq!(chunk, chunk_of(*b"iTXt", data(chunk)), "{name}: checksum");
        let shown = read_photo_metadata(&path).unwrap().fields;
        assert_eq!(shown.description.as_deref(), Some("New caption"), "{name}");
        assert_eq!(shown.headline.is_some(), had_a_headline, "{name}");
        assert!(!sidecar_beside(&path).exists(), "{name}");
    }
}

#[test]
fn a_turn_and_a_caption_follow_into_the_camera_data_a_png_already_has() {
    for camera in [Some(camera_data()), None] {
        let chunks: Vec<Vec<u8>> = camera.iter().cloned().chain([picture_data()]).collect();
        let (_folder, path) = saved_as("a.png", &png(&chunks));

        change_saved_to(&path, |metadata| {
            metadata.fields.description = Some("New caption".into());
            metadata.set_rating(Rating::new(4).unwrap());
            metadata.orientation = Some(Orientation::Rotate90);
        })
        .unwrap();

        let shown = read_photo_metadata(&path).unwrap();
        assert_eq!(shown.orientation, Some(Orientation::Rotate90));
        assert_eq!(shown.rating, Rating::new(4).unwrap());
        let written = fs::read(&path).unwrap();
        let chunks = chunks_of(&written).0;
        let exif: Vec<&&[u8]> = chunks
            .iter()
            .filter(|chunk| kind(chunk) == b"eXIf")
            .collect();
        assert_eq!(exif.len(), usize::from(camera.is_some()));
        for chunk in exif {
            let held = blocks_of(&mut Cursor::new(data(chunk))).unwrap();
            assert_eq!(held.orientation, Some(6));
            assert_eq!(
                held.repeats[&DESCRIPTION_TAG].as_deref(),
                Some(&b"New caption\0"[..])
            );
            assert_eq!(*chunk, chunk_of(*b"eXIf", data(chunk)), "checksum");
        }
    }
}

#[test]
fn a_png_that_cannot_be_rewritten_whole_is_left_alone_and_the_caption_goes_beside_it() {
    let whole = png(&[picture_data()]);
    let xmp = xmp_chunk(&old_packet());
    let broken_zip = [XMP_KEYWORD, &[1, DEFLATE, 0, 0], b"not zlib"].concat();
    let mut oversized = png(&[picture_data()]);
    oversized.splice(33..37, u32::MAX.to_be_bytes());
    let cases: [(&str, Vec<u8>); 10] = [
        ("cut off", whole[..whole.len() - 6].to_vec()),
        ("no end chunk", whole[..whole.len() - 12].to_vec()),
        ("no picture", png(&[comment()])),
        (
            "two XMP chunks",
            png(&[xmp.clone(), picture_data(), xmp.clone()]),
        ),
        (
            "two camera chunks",
            png(&[camera_data(), camera_data(), picture_data()]),
        ),
        (
            "broken XMP",
            png(&[xmp_chunk(b"<x:xmpmeta"), picture_data()]),
        ),
        (
            "broken compression",
            png(&[chunk_of(*b"iTXt", &broken_zip), picture_data()]),
        ),
        ("a JPEG by another name", vec![0xFF, 0xD8, 0xFF, 0xD9]),
        (
            "no header first",
            [SIGNATURE, &picture_data(), &whole[8..]].concat(),
        ),
        ("a chunk of 4 GB", oversized),
    ];
    for (name, original) in cases {
        let (folder, path) = saved_as("a.png", &original);

        change_saved_to(&path, |metadata| {
            metadata.fields.description = Some("New caption".into());
        })
        .unwrap();

        assert_eq!(fs::read(&path).unwrap(), original, "{name}");
        assert!(sidecar_beside(&path).exists(), "{name}");
        let shown = read_photo_metadata(&path).unwrap().fields.description;
        assert_eq!(shown.as_deref(), Some("New caption"), "{name}");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2, "{name}");
    }
}

#[test]
fn a_damaged_png_never_panics_and_a_copy_made_of_one_reads_back() {
    let original = png(&[camera_data(), compressed_xmp_chunk(), picture_data()]);
    let cut_short = (0..original.len()).map(|length| original[..length].to_vec());
    let one_byte_off = (0..original.len()).flat_map(|position| {
        [0x01, 0xFF].map(|flipped| {
            let mut damaged = original.clone();
            damaged[position] ^= flipped;
            damaged
        })
    });
    for damaged in cut_short.chain(one_byte_off) {
        let copy = copy_with_metadata_inside(Path::new("a.png"), &damaged, None, |mut shown| {
            shown.fields.description = Some("New caption".into());
            shown.orientation = Some(Orientation::Rotate180);
            shown
        });

        let Ok(CopyWithMetadata {
            file: Some(file), ..
        }) = copy
        else {
            continue;
        };
        let held = blocks_of_a_png(&mut Cursor::new(&file[..])).unwrap();
        let packet = String::from_utf8(held.xmp_packet.unwrap()).unwrap();
        let shown = read_metadata(&parse_xmp(&packet).unwrap()).fields;
        assert_eq!(shown.description.as_deref(), Some("New caption"));
    }
}
