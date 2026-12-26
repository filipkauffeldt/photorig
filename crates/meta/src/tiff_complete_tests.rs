use std::fs;
use std::io::Cursor;

use super::*;
use crate::capture_time::Endian;
use crate::tiff::tests::{dng_beside, iim_block, long, packet, short, tiff_holding};
use crate::tiff::{IPTC_TAG, XMP_TAG};
use crate::tiff_rewrite::{NewBlocks, rewrite_tiff_file};

const ORDER: Endian = Endian::Little;
const FIRST: usize = 8;
const SUB: usize = 100;
const CHAINED: usize = 150;
const PIXELS: usize = 200;
const PIXEL_BYTES: u32 = 8;
const PACKET: usize = PIXELS + 3 * PIXEL_BYTES as usize;

fn directory(entries: &[(u16, u32)], next: usize) -> Vec<u8> {
    let mut bytes = short(ORDER, entries.len() as u16);
    for &(tag, value) in entries {
        bytes.extend(short(ORDER, tag));
        bytes.extend(short(ORDER, LONG_TYPE));
        bytes.extend(long(ORDER, 1));
        bytes.extend(long(ORDER, value));
    }
    bytes.extend(long(ORDER, next as u32));
    bytes
}

// A strip in the first directory, a tile in its SubIFD and a preview in the directory after it.
fn complete_dng() -> Vec<u8> {
    let xmp = packet("");
    let mut iim = iim_block();
    iim.resize(iim.len().next_multiple_of(4), 0);
    let mut file = b"II".to_vec();
    file.extend(short(ORDER, 42));
    file.extend(long(ORDER, FIRST as u32));
    let entries = [
        (0x0111, PIXELS as u32),
        (0x0117, PIXEL_BYTES),
        (SUB_IFDS_TAG, SUB as u32),
        (XMP_TAG, PACKET as u32),
        (IPTC_TAG, (PACKET + xmp.len()) as u32),
    ];
    file.extend(directory(&entries, CHAINED));
    let packet_count = FIRST + 2 + 3 * 12 + 4;
    file[packet_count - 2..packet_count].copy_from_slice(&short(ORDER, 1));
    file[packet_count..packet_count + 4].copy_from_slice(&long(ORDER, xmp.len() as u32));
    let iim_count = packet_count + 12;
    file[iim_count..iim_count + 4].copy_from_slice(&long(ORDER, iim.len() as u32 / 4));
    file.resize(SUB, 0);
    let tile = [(0x0144, PIXELS as u32 + PIXEL_BYTES), (0x0145, PIXEL_BYTES)];
    file.extend(directory(&tile, 0));
    file.resize(CHAINED, 0);
    let preview = [
        (0x0201, PIXELS as u32 + 2 * PIXEL_BYTES),
        (0x0202, PIXEL_BYTES),
    ];
    file.extend(directory(&preview, 0));
    file.resize(PIXELS, 0);
    file.resize(PACKET, 7);
    file.extend(xmp.bytes());
    file.extend(iim);
    file
}

fn value_of(file: &[u8], tag: u16) -> usize {
    let wanted = [short(ORDER, tag), short(ORDER, LONG_TYPE)].concat();
    let entry = file.windows(4).position(|window| window == wanted).unwrap();
    entry + ENTRY_VALUE_POSITION
}

fn patched(position: usize, value: u32) -> Vec<u8> {
    let mut file = complete_dng();
    file[position..position + 4].copy_from_slice(&long(ORDER, value));
    file
}

fn both_blocks_anew() -> NewBlocks {
    NewBlocks {
        xmp_packet: Some(packet("<xmp:Label>Red</xmp:Label>").into_bytes()),
        iim_block: Some(iim_block()),
        ..NewBlocks::default()
    }
}

fn written_into(file: &[u8]) -> (Result<bool>, Vec<u8>) {
    let (_folder, path) = dng_beside(file, None);
    let written = rewrite_tiff_file(&path, |_, _| Ok(both_blocks_anew()));
    (written.map(|_| true), fs::read(&path).unwrap())
}

#[test]
fn a_dng_that_ends_before_its_own_data_is_refused_and_left_as_it_is() {
    let complete = complete_dng();
    let past_the_end = complete.len() as u32;
    let mut cut_in_the_packet = complete.clone();
    cut_in_the_packet.pop();
    let first_next = FIRST + 2 + 5 * 12;
    let cases = [
        ("cut short", cut_in_the_packet),
        ("strip", patched(value_of(&complete, 0x0117), past_the_end)),
        ("tile", patched(value_of(&complete, 0x0145), past_the_end)),
        (
            "preview",
            patched(value_of(&complete, 0x0202), past_the_end),
        ),
        (
            "tile offset",
            patched(value_of(&complete, 0x0144), u32::MAX),
        ),
        (
            "SubIFD",
            patched(value_of(&complete, SUB_IFDS_TAG), past_the_end),
        ),
        ("chained directory", patched(first_next, u32::MAX)),
        ("first directory", patched(4, past_the_end)),
    ];

    for (name, file) in cases {
        let (written, after) = written_into(&file);

        assert!(
            matches!(written, Err(MetaError::FileIncomplete)),
            "{name}: {written:?}"
        );
        assert_eq!(after, file, "{name}");
    }
}

#[test]
fn bounds_what_a_hostile_dng_makes_the_check_follow() {
    let complete = complete_dng();
    let tile_count = value_of(&complete, 0x0144) - 4;
    let chained_next = CHAINED + 2 + 2 * 12;
    let looping = patched(chained_next, FIRST as u32);

    let mut hostile = patched(tile_count, MOST_NUMBERS as u32 + 1);
    hostile.resize(5 << 20, 0);
    let (refused, after) = written_into(&hostile);
    assert!(matches!(refused, Err(MetaError::TiffDirectoryDamaged)));
    assert_eq!(after, hostile);

    let mut read = Cursor::new(&looping);
    let first = read_directory(&mut read, ORDER, FIRST as u64)
        .unwrap()
        .unwrap();
    what_a_whole_file_points_at(&mut read, &first, looping.len() as u64).unwrap();
    assert!(written_into(&complete).0.unwrap());
}

#[test]
fn a_save_that_would_overwrite_image_data_is_refused_and_leaves_the_file_as_it_is() {
    let complete = complete_dng();
    let iim = PACKET as u32 + packet("").len() as u32;
    let cases = [
        ("a strip in the header", 0x0111, 4),
        ("a tile in the packet", 0x0144, PACKET as u32),
        ("a preview in the IPTC", 0x0201, iim),
    ];

    for (name, offsets_tag, offset) in cases {
        let file = patched(value_of(&complete, offsets_tag), offset);

        let (written, after) = written_into(&file);

        assert!(
            matches!(written, Err(MetaError::TiffDirectoryDamaged)),
            "{name}: {written:?}"
        );
        assert_eq!(after, file, "{name}");
    }
}

#[test]
fn bytes_a_later_directory_points_at_are_not_blanked() {
    let complete = complete_dng();
    // the preview's offset made a plain value of eight bytes, lying in the packet
    let entry = value_of(&complete, 0x0201) - ENTRY_VALUE_POSITION;
    let mut file = complete.clone();
    file[entry..entry + 4].copy_from_slice(&[0x00, 0x90, 1, 0]);
    file[entry + 4..entry + 8].copy_from_slice(&long(ORDER, 8));
    file[entry + 8..entry + 12].copy_from_slice(&long(ORDER, PACKET as u32));

    let (written, after) = written_into(&file);

    assert!(written.unwrap());
    let held = PACKET..PACKET + 8;
    assert_eq!(after[held.clone()], file[held]);
}

// A 4 by 4 YCbCr thumbnail declaring three bytes a pixel, holding `held` bytes of its 4:2:0 24.
fn dng_with_a_ycbcr_thumbnail(
    bits: &[u16],
    compression: u16,
    subsampling: Option<[u16; 2]>,
    strips: u32,
    held: u32,
) -> Vec<u8> {
    let shorts = |values: &[u16]| {
        values
            .iter()
            .flat_map(|&value| short(ORDER, value))
            .collect::<Vec<u8>>()
    };
    let declared_per_strip = 4 * 4 * 3 / strips;
    let longs = |first: u32, step: u32| {
        (0..strips)
            .flat_map(|strip| long(ORDER, first + strip * step))
            .collect::<Vec<u8>>()
    };
    let with_strips_at = |start: u32| {
        let mut entries = vec![
            (0x0100, 3, shorts(&[4])),
            (0x0101, 3, shorts(&[4])),
            (0x0102, 3, shorts(bits)),
            (0x0103, 3, shorts(&[compression])),
            (0x0106, 3, shorts(&[6])),
            (0x0111, 4, longs(start, 24 / strips)),
            (0x0116, 3, shorts(&[4 / strips as u16])),
            (0x0117, 4, longs(declared_per_strip, 0)),
            (XMP_TAG, 1, packet("").into_bytes()),
        ];
        if let Some(subsampling) = subsampling {
            entries.push((0x0212, 3, shorts(&subsampling)));
        }
        tiff_holding(ORDER, &entries)
    };
    let mut file = with_strips_at(with_strips_at(0).len() as u32);
    file.resize(file.len() + held as usize, 7);
    file
}

#[test]
fn a_thumbnail_declaring_more_than_its_subsampling_needs_is_cut_only_when_short_of_that() {
    let eight: &[u16] = &[8, 8, 8];
    let cases = [
        ("4:2:0 by default", eight, 1, None, 1, 24, true),
        ("4:2:0 cut into", eight, 1, None, 1, 23, false),
        ("Samsung's 12 bits", &[12], 1, None, 1, 24, true),
        ("16 bits", &[16, 16, 16], 1, None, 1, 24, false),
        ("in two strips", eight, 1, None, 2, 24, true),
        ("the second strip cut into", eight, 1, None, 2, 23, false),
        ("4:2:2", eight, 1, Some([2, 1]), 1, 32, true),
        ("4:2:2 cut into", eight, 1, Some([2, 1]), 1, 31, false),
        ("compressed", eight, 7, None, 1, 24, false),
    ];

    for (name, bits, compression, subsampling, strips, held, is_whole) in cases {
        let file = dng_with_a_ycbcr_thumbnail(bits, compression, subsampling, strips, held);

        let (written, after) = written_into(&file);

        match is_whole {
            true => assert!(written.is_ok(), "{name}: {written:?}"),
            false => {
                assert!(
                    matches!(written, Err(MetaError::FileIncomplete)),
                    "{name}: {written:?}"
                );
                assert_eq!(after, file, "{name}");
            }
        }
    }
}

// The complete DNG with its chain led on from the last directory to `tail`.
fn chained_on_to(tail: &[u8]) -> Vec<u8> {
    let complete = complete_dng();
    let mut file = patched(CHAINED + 2 + 2 * 12, complete.len() as u32);
    file.extend(tail);
    file
}

fn start_of_a_directory(count: u16, first_type: u16) -> Vec<u8> {
    let mut bytes = short(ORDER, count);
    bytes.extend(short(ORDER, 0x0100));
    bytes.extend(short(ORDER, first_type));
    bytes.resize(2 + 12, 0);
    bytes
}

#[test]
fn a_next_directory_that_is_none_is_ignored_but_a_cut_one_is_refused() {
    let cases = [
        (
            "no known type",
            start_of_a_directory(u16::MAX, u16::MAX),
            true,
        ),
        (
            "too many entries",
            start_of_a_directory(600, LONG_TYPE),
            true,
        ),
        (
            "cut after its first entry",
            start_of_a_directory(5, LONG_TYPE),
            false,
        ),
        ("cut within its first entry", short(ORDER, 5), false),
    ];

    for (name, tail, is_whole) in cases {
        let file = chained_on_to(&tail);

        let (written, after) = written_into(&file);

        match is_whole {
            true => assert!(written.is_ok(), "{name}: {written:?}"),
            false => {
                assert!(
                    matches!(written, Err(MetaError::FileIncomplete)),
                    "{name}: {written:?}"
                );
                assert_eq!(after, file, "{name}");
            }
        }
    }
}

const EXIF_POINTER_TAG: u16 = 0x8769;
const GPS_POINTER_TAG: u16 = 0x8825;
const ASCII_TYPE: u16 = 2;

// A DNG ending in the directory `pointer_tag` leads to, and after it that directory's one value.
fn dng_ending_in_the_directory_of(pointer_tag: u16) -> Vec<u8> {
    let with_pointer_to = |offset: u32| {
        let entries = [
            (pointer_tag, LONG_TYPE, long(ORDER, offset)),
            (XMP_TAG, 1, packet("").into_bytes()),
        ];
        tiff_holding(ORDER, &entries)
    };
    let start = with_pointer_to(0).len() as u32;
    let mut file = with_pointer_to(start);
    let value_start = start + 2 + 12 + 4;
    file.extend(short(ORDER, 1));
    file.extend(short(ORDER, 0x0002));
    file.extend(short(ORDER, ASCII_TYPE));
    file.extend(long(ORDER, 8));
    file.extend(long(ORDER, value_start));
    file.extend(long(ORDER, 0));
    file.extend(b"a value\0");
    file
}

#[test]
fn the_exif_and_gps_directories_must_end_before_the_file_does_too() {
    for (name, pointer_tag) in [("EXIF", EXIF_POINTER_TAG), ("GPS", GPS_POINTER_TAG)] {
        let complete = dng_ending_in_the_directory_of(pointer_tag);
        let directory_start = complete.len() - 8 - (2 + 12 + 4);
        let cuts = [
            ("in its value", complete.len() - 1),
            ("in the directory", directory_start + 8),
            ("before the directory", directory_start),
        ];

        assert!(written_into(&complete).0.is_ok(), "{name}");
        for (cut, length) in cuts {
            let file = &complete[..length];

            let (written, after) = written_into(file);

            assert!(
                matches!(written, Err(MetaError::FileIncomplete)),
                "{name} cut {cut}: {written:?}"
            );
            assert_eq!(after, file, "{name} cut {cut}");
        }
        let mut junk = complete[..directory_start].to_vec();
        junk.extend(start_of_a_directory(u16::MAX, u16::MAX));
        assert!(written_into(&junk).0.is_ok(), "{name}");
    }
}

#[test]
fn what_exif_and_gps_point_at_is_not_blanked() {
    for (name, pointer_tag) in [("EXIF", EXIF_POINTER_TAG), ("GPS", GPS_POINTER_TAG)] {
        let mut file = dng_ending_in_the_directory_of(pointer_tag);
        // the XMP packet is the first value after the first directory
        let packet_start = 8 + 2 + 2 * 12 + 4;
        let value_offset = file.len() - 8 - 4 - 4;
        file[value_offset..value_offset + 4].copy_from_slice(&long(ORDER, packet_start as u32));

        let (written, after) = written_into(&file);

        assert!(written.is_ok(), "{name}: {written:?}");
        let held = packet_start..packet_start + 8;
        assert_eq!(after[held.clone()], file[held], "{name}");
    }
}
